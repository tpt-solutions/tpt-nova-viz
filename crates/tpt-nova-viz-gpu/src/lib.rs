// SPDX-License-Identifier: MIT OR Apache-2.0
//! Optional Vulkan compute path for volume rendering, through `ash`. It is a port of the CPU
//! raycaster in `tpt-nova-viz-soft` and must produce the same pixels, within one 8-bit step.
//!
//! The Vulkan loader is opened at run time, so the crate builds without a GPU. [`GpuContext::new`]
//! returns `VizError::Unsupported` when there is no loader or no device with a compute queue.
//! The kernel is `shaders/volume.comp`, and `shaders/volume.comp.spv` is the checked-in build.
//! Recompile it with the command at the top of that file when the GLSL changes.
use ash::{vk, Device, Entry, Instance};
use std::ffi::CStr;
use std::io::Cursor;
use tpt_nova_viz_core::{DVec3, RgbaImage, VizError, VizResult};
use tpt_nova_viz_soft::{RayView, RaycastParams};

const SPIRV: &[u8] = include_bytes!("../shaders/volume.comp.spv");
/// Threads per workgroup side. Must match `local_size_x/y` in the shader.
const LOCAL: u32 = 8;
/// Size of the uniform block: ten vec4s.
const PARAMS_BYTES: usize = 10 * 16;

/// A Vulkan device with the volume pipeline built on it.
pub struct GpuContext {
    _entry: Entry,
    instance: Instance,
    device: Device,
    queue: vk::Queue,
    memory: vk::PhysicalDeviceMemoryProperties,
    set_layout: vk::DescriptorSetLayout,
    pipeline_layout: vk::PipelineLayout,
    pipeline: vk::Pipeline,
    shader: vk::ShaderModule,
    pool: vk::DescriptorPool,
    command_pool: vk::CommandPool,
    device_name: String,
}

/// A volume uploaded to the device. It must not outlive the [`GpuContext`] it came from.
pub struct GpuVolume<'a> {
    ctx: &'a GpuContext,
    buffer: vk::Buffer,
    memory: vk::DeviceMemory,
    dims: [usize; 3],
    spacing: DVec3,
    len: usize,
}

fn unsupported<E: std::fmt::Debug>(what: &'static str) -> impl FnOnce(E) -> VizError {
    move |e| VizError::Unsupported(format!("{what}: {e:?}"))
}

impl GpuContext {
    /// Opens the Vulkan loader and creates a device with a compute queue. A discrete GPU is
    /// preferred over an integrated one.
    pub fn new() -> VizResult<Self> {
        let entry = unsafe { Entry::load() }.map_err(unsupported("Vulkan loader"))?;
        let app = vk::ApplicationInfo::default().api_version(vk::API_VERSION_1_0);
        let info = vk::InstanceCreateInfo::default().application_info(&app);
        let instance = unsafe { entry.create_instance(&info, None) }
            .map_err(unsupported("create instance"))?;

        match Self::build(entry, instance) {
            Ok(ctx) => Ok(ctx),
            Err(boxed) => {
                let (entry, instance, err) = *boxed;
                unsafe { instance.destroy_instance(None) };
                drop(entry);
                Err(err)
            }
        }
    }

    /// The rest of [`GpuContext::new`]. On failure the instance is handed back, so the caller
    /// destroys it.
    fn build(entry: Entry, instance: Instance) -> Result<Self, Box<(Entry, Instance, VizError)>> {
        macro_rules! tryv {
            ($e:expr, $what:expr) => {
                match $e {
                    Ok(v) => v,
                    Err(e) => {
                        let err = VizError::Unsupported(format!("{}: {e:?}", $what));
                        return Err(Box::new((entry, instance, err)));
                    }
                }
            };
        }

        let pdevs = tryv!(
            unsafe { instance.enumerate_physical_devices() },
            "enumerate devices"
        );
        // (device, compute queue family, is discrete, name)
        let mut best: Option<(vk::PhysicalDevice, u32, bool, String)> = None;
        for pd in pdevs {
            let props = unsafe { instance.get_physical_device_properties(pd) };
            let families = unsafe { instance.get_physical_device_queue_family_properties(pd) };
            let Some(q) = families
                .iter()
                .position(|f| f.queue_flags.contains(vk::QueueFlags::COMPUTE))
            else {
                continue;
            };
            let discrete = props.device_type == vk::PhysicalDeviceType::DISCRETE_GPU;
            let name = unsafe { CStr::from_ptr(props.device_name.as_ptr()) }
                .to_string_lossy()
                .into_owned();
            let better = best.as_ref().is_none_or(|b| discrete && !b.2);
            if better {
                best = Some((pd, q as u32, discrete, name));
            }
        }
        let Some((pd, qf, _, device_name)) = best else {
            let err = VizError::Unsupported("no Vulkan device with a compute queue".into());
            return Err(Box::new((entry, instance, err)));
        };

        let priorities = [1.0f32];
        let queue_info = vk::DeviceQueueCreateInfo::default()
            .queue_family_index(qf)
            .queue_priorities(&priorities);
        let dev_info =
            vk::DeviceCreateInfo::default().queue_create_infos(std::slice::from_ref(&queue_info));
        let device = tryv!(
            unsafe { instance.create_device(pd, &dev_info, None) },
            "create device"
        );
        let queue = unsafe { device.get_device_queue(qf, 0) };
        let memory = unsafe { instance.get_physical_device_memory_properties(pd) };

        let words = tryv!(
            ash::util::read_spv(&mut Cursor::new(SPIRV)),
            "read the volume shader"
        );
        let shader_info = vk::ShaderModuleCreateInfo::default().code(&words);
        let shader = tryv!(
            unsafe { device.create_shader_module(&shader_info, None) },
            "create the shader"
        );

        let binding = |i: u32, ty: vk::DescriptorType| {
            vk::DescriptorSetLayoutBinding::default()
                .binding(i)
                .descriptor_type(ty)
                .descriptor_count(1)
                .stage_flags(vk::ShaderStageFlags::COMPUTE)
        };
        let bindings = [
            binding(0, vk::DescriptorType::UNIFORM_BUFFER),
            binding(1, vk::DescriptorType::STORAGE_BUFFER),
            binding(2, vk::DescriptorType::STORAGE_BUFFER),
            binding(3, vk::DescriptorType::STORAGE_BUFFER),
        ];
        let set_info = vk::DescriptorSetLayoutCreateInfo::default().bindings(&bindings);
        let set_layout = tryv!(
            unsafe { device.create_descriptor_set_layout(&set_info, None) },
            "descriptor layout"
        );
        let set_layouts = [set_layout];
        let layout_info = vk::PipelineLayoutCreateInfo::default().set_layouts(&set_layouts);
        let pipeline_layout = tryv!(
            unsafe { device.create_pipeline_layout(&layout_info, None) },
            "pipeline layout"
        );
        let stage = vk::PipelineShaderStageCreateInfo::default()
            .stage(vk::ShaderStageFlags::COMPUTE)
            .module(shader)
            .name(c"main");
        let pipe_info = vk::ComputePipelineCreateInfo::default()
            .stage(stage)
            .layout(pipeline_layout);
        let pipeline = tryv!(
            unsafe {
                device.create_compute_pipelines(vk::PipelineCache::null(), &[pipe_info], None)
            }
            .map(|p| p[0])
            .map_err(|(_, e)| e),
            "compute pipeline"
        );
        let pool_sizes = [
            vk::DescriptorPoolSize {
                ty: vk::DescriptorType::UNIFORM_BUFFER,
                descriptor_count: 1,
            },
            vk::DescriptorPoolSize {
                ty: vk::DescriptorType::STORAGE_BUFFER,
                descriptor_count: 3,
            },
        ];
        let pool_info = vk::DescriptorPoolCreateInfo::default()
            .max_sets(1)
            .pool_sizes(&pool_sizes);
        let pool = tryv!(
            unsafe { device.create_descriptor_pool(&pool_info, None) },
            "descriptor pool"
        );
        let cmd_info = vk::CommandPoolCreateInfo::default()
            .queue_family_index(qf)
            .flags(vk::CommandPoolCreateFlags::RESET_COMMAND_BUFFER);
        let command_pool = tryv!(
            unsafe { device.create_command_pool(&cmd_info, None) },
            "command pool"
        );

        Ok(Self {
            _entry: entry,
            instance,
            device,
            queue,
            memory,
            set_layout,
            pipeline_layout,
            pipeline,
            shader,
            pool,
            command_pool,
            device_name,
        })
    }

    /// The name the driver reports for the chosen device.
    pub fn device_name(&self) -> &str {
        &self.device_name
    }

    /// Copies a volume to the device. `data` holds `dims[0] * dims[1] * dims[2]` samples, x
    /// fastest, as for `RaycastParams`.
    pub fn upload(
        &self,
        dims: [usize; 3],
        spacing: DVec3,
        data: &[f32],
    ) -> VizResult<GpuVolume<'_>> {
        let count = dims.iter().product::<usize>();
        if count == 0 || data.len() != count {
            return Err(VizError::InvalidArgument(format!(
                "volume has {} samples but its dimensions need {count}",
                data.len()
            )));
        }
        // SAFETY: f32 has no padding and every bit pattern is a valid byte, so the samples can
        // be viewed as bytes. The slice covers exactly `data`.
        let bytes = unsafe {
            std::slice::from_raw_parts(data.as_ptr().cast::<u8>(), std::mem::size_of_val(data))
        };
        let (buffer, memory) =
            self.buffer(bytes.len() as u64, vk::BufferUsageFlags::STORAGE_BUFFER)?;
        self.write(memory, bytes)?;
        Ok(GpuVolume {
            ctx: self,
            buffer,
            memory,
            dims,
            spacing,
            len: data.len(),
        })
    }

    /// Renders `vol` through `view` into a `width` x `height` image, as `SoftRenderer::render_volume`
    /// does. `params` supplies the window, level, step, density, clip plane and lookup table. Its
    /// `dims`, `spacing` and `data` must be the ones `vol` was uploaded with.
    pub fn render_volume(
        &self,
        vol: &GpuVolume<'_>,
        params: &RaycastParams,
        view: &RayView,
        width: u32,
        height: u32,
    ) -> VizResult<RgbaImage> {
        if width == 0 || height == 0 {
            return Err(VizError::InvalidArgument(
                "image size must be at least 1 x 1".into(),
            ));
        }
        if params.dims != vol.dims || params.spacing != vol.spacing || params.data.len() != vol.len
        {
            return Err(VizError::InvalidArgument(
                "params do not describe the uploaded volume".into(),
            ));
        }
        if params.lut.len() < 2 {
            return Err(VizError::InvalidArgument(
                "the lookup table needs two entries".into(),
            ));
        }
        let uniform = params_bytes(params, view, width, height)?;
        let lut_bytes = flat_bytes(params.lut);
        let out_len = width as u64 * height as u64 * 16;

        let (uniform_buf, uniform_mem) =
            self.buffer(uniform.len() as u64, vk::BufferUsageFlags::UNIFORM_BUFFER)?;
        let (lut_buf, lut_mem) =
            self.buffer(lut_bytes.len() as u64, vk::BufferUsageFlags::STORAGE_BUFFER)?;
        let (out_buf, out_mem) = self.buffer(out_len, vk::BufferUsageFlags::STORAGE_BUFFER)?;
        let result = (|| {
            self.write(uniform_mem, &uniform)?;
            self.write(lut_mem, &lut_bytes)?;
            self.dispatch(
                [
                    (
                        uniform_buf,
                        vk::DescriptorType::UNIFORM_BUFFER,
                        uniform.len() as u64,
                    ),
                    (vol.buffer, vk::DescriptorType::STORAGE_BUFFER, 0),
                    (
                        lut_buf,
                        vk::DescriptorType::STORAGE_BUFFER,
                        lut_bytes.len() as u64,
                    ),
                    (out_buf, vk::DescriptorType::STORAGE_BUFFER, out_len),
                ],
                width,
                height,
            )?;
            self.read(out_mem, out_len as usize)
        })();
        self.free_buffer(uniform_buf, uniform_mem);
        self.free_buffer(lut_buf, lut_mem);
        self.free_buffer(out_buf, out_mem);

        let floats = result?;
        let mut image = RgbaImage::new(width, height);
        // The shader writes premultiplied colour and opacity as f32 per pixel. The CPU path rounds
        // the same values to 8 bits, so do the same here.
        let (dst_px, _) = image.pixels.as_chunks_mut::<4>();
        let (src_px, _) = floats.as_chunks::<16>();
        for (dst, src) in dst_px.iter_mut().zip(src_px) {
            for c in 0..4 {
                let v = f32::from_le_bytes(src[c * 4..c * 4 + 4].try_into().unwrap());
                dst[c] = (v.clamp(0.0, 1.0) * 255.0).round() as u8;
            }
        }
        Ok(image)
    }

    /// Binds the buffers, runs one workgroup grid over the image, and waits for it to finish.
    fn dispatch(
        &self,
        bindings: [(vk::Buffer, vk::DescriptorType, u64); 4],
        width: u32,
        height: u32,
    ) -> VizResult<()> {
        let d = &self.device;
        let map = |e| VizError::Unsupported(format!("Vulkan: {e:?}"));
        unsafe { d.reset_descriptor_pool(self.pool, vk::DescriptorPoolResetFlags::empty()) }
            .map_err(map)?;
        let set_layouts = [self.set_layout];
        let alloc = vk::DescriptorSetAllocateInfo::default()
            .descriptor_pool(self.pool)
            .set_layouts(&set_layouts);
        let set = unsafe { d.allocate_descriptor_sets(&alloc) }.map_err(map)?[0];

        let infos: Vec<[vk::DescriptorBufferInfo; 1]> = bindings
            .iter()
            .map(|&(buffer, _, range)| {
                let range = if range == 0 { vk::WHOLE_SIZE } else { range };
                [vk::DescriptorBufferInfo {
                    buffer,
                    offset: 0,
                    range,
                }]
            })
            .collect();
        let writes: Vec<vk::WriteDescriptorSet> = bindings
            .iter()
            .enumerate()
            .map(|(i, &(_, ty, _))| {
                vk::WriteDescriptorSet::default()
                    .dst_set(set)
                    .dst_binding(i as u32)
                    .descriptor_type(ty)
                    .buffer_info(&infos[i])
            })
            .collect();
        unsafe { d.update_descriptor_sets(&writes, &[]) };

        let cb_alloc = vk::CommandBufferAllocateInfo::default()
            .command_pool(self.command_pool)
            .level(vk::CommandBufferLevel::PRIMARY)
            .command_buffer_count(1);
        let cb = unsafe { d.allocate_command_buffers(&cb_alloc) }.map_err(map)?[0];
        let begin = vk::CommandBufferBeginInfo::default()
            .flags(vk::CommandBufferUsageFlags::ONE_TIME_SUBMIT);
        let sets = [set];
        unsafe {
            d.begin_command_buffer(cb, &begin).map_err(map)?;
            d.cmd_bind_pipeline(cb, vk::PipelineBindPoint::COMPUTE, self.pipeline);
            d.cmd_bind_descriptor_sets(
                cb,
                vk::PipelineBindPoint::COMPUTE,
                self.pipeline_layout,
                0,
                &sets,
                &[],
            );
            d.cmd_dispatch(cb, width.div_ceil(LOCAL), height.div_ceil(LOCAL), 1);
            d.end_command_buffer(cb).map_err(map)?;
        }

        let fence =
            unsafe { d.create_fence(&vk::FenceCreateInfo::default(), None) }.map_err(map)?;
        let cbs = [cb];
        let submit = vk::SubmitInfo::default().command_buffers(&cbs);
        let run = unsafe {
            d.queue_submit(self.queue, &[submit], fence)
                .map_err(map)
                .and_then(|()| d.wait_for_fences(&[fence], true, u64::MAX).map_err(map))
        };
        unsafe {
            d.destroy_fence(fence, None);
            d.free_command_buffers(self.command_pool, &[cb]);
        }
        run
    }

    /// Creates a host-visible, host-coherent buffer. Simple and correct on every driver; a
    /// device-local copy path is the next step if upload time matters.
    fn buffer(
        &self,
        size: u64,
        usage: vk::BufferUsageFlags,
    ) -> VizResult<(vk::Buffer, vk::DeviceMemory)> {
        let map = |e| VizError::Unsupported(format!("Vulkan: {e:?}"));
        let size = size.max(4);
        let info = vk::BufferCreateInfo::default()
            .size(size)
            .usage(usage)
            .sharing_mode(vk::SharingMode::EXCLUSIVE);
        let buffer = unsafe { self.device.create_buffer(&info, None) }.map_err(map)?;
        let req = unsafe { self.device.get_buffer_memory_requirements(buffer) };
        let want = vk::MemoryPropertyFlags::HOST_VISIBLE | vk::MemoryPropertyFlags::HOST_COHERENT;
        let type_index = (0..self.memory.memory_type_count).find(|&i| {
            req.memory_type_bits & (1 << i) != 0
                && self.memory.memory_types[i as usize]
                    .property_flags
                    .contains(want)
        });
        let Some(type_index) = type_index else {
            unsafe { self.device.destroy_buffer(buffer, None) };
            return Err(VizError::Unsupported(
                "no host-visible memory for the buffer".into(),
            ));
        };
        let alloc = vk::MemoryAllocateInfo::default()
            .allocation_size(req.size)
            .memory_type_index(type_index);
        let memory = match unsafe { self.device.allocate_memory(&alloc, None) } {
            Ok(m) => m,
            Err(e) => {
                unsafe { self.device.destroy_buffer(buffer, None) };
                return Err(map(e));
            }
        };
        if let Err(e) = unsafe { self.device.bind_buffer_memory(buffer, memory, 0) } {
            self.free_buffer(buffer, memory);
            return Err(map(e));
        }
        Ok((buffer, memory))
    }

    fn free_buffer(&self, buffer: vk::Buffer, memory: vk::DeviceMemory) {
        unsafe {
            self.device.destroy_buffer(buffer, None);
            self.device.free_memory(memory, None);
        }
    }

    fn write(&self, memory: vk::DeviceMemory, bytes: &[u8]) -> VizResult<()> {
        let map = |e| VizError::Unsupported(format!("Vulkan: {e:?}"));
        unsafe {
            let ptr = self
                .device
                .map_memory(memory, 0, bytes.len() as u64, vk::MemoryMapFlags::empty())
                .map_err(map)?;
            std::ptr::copy_nonoverlapping(bytes.as_ptr(), ptr.cast::<u8>(), bytes.len());
            self.device.unmap_memory(memory);
        }
        Ok(())
    }

    fn read(&self, memory: vk::DeviceMemory, len: usize) -> VizResult<Vec<u8>> {
        let map = |e| VizError::Unsupported(format!("Vulkan: {e:?}"));
        let mut out = vec![0u8; len];
        unsafe {
            let ptr = self
                .device
                .map_memory(memory, 0, len as u64, vk::MemoryMapFlags::empty())
                .map_err(map)?;
            std::ptr::copy_nonoverlapping(ptr.cast::<u8>(), out.as_mut_ptr(), len);
            self.device.unmap_memory(memory);
        }
        Ok(out)
    }
}

impl Drop for GpuContext {
    fn drop(&mut self) {
        unsafe {
            let _ = self.device.device_wait_idle();
            self.device.destroy_command_pool(self.command_pool, None);
            self.device.destroy_descriptor_pool(self.pool, None);
            self.device.destroy_pipeline(self.pipeline, None);
            self.device
                .destroy_pipeline_layout(self.pipeline_layout, None);
            self.device
                .destroy_descriptor_set_layout(self.set_layout, None);
            self.device.destroy_shader_module(self.shader, None);
            self.device.destroy_device(None);
            self.instance.destroy_instance(None);
        }
    }
}

impl Drop for GpuVolume<'_> {
    fn drop(&mut self) {
        self.ctx.free_buffer(self.buffer, self.memory);
    }
}

/// The uniform block the shader reads, as bytes in the order of its `Params` fields. It repeats
/// the camera basis and the settings that `SoftRenderer` derives for the same view.
fn params_bytes(p: &RaycastParams, view: &RayView, width: u32, height: u32) -> VizResult<Vec<u8>> {
    let forward = (view.target - view.eye)
        .try_normalize()
        .ok_or_else(|| VizError::InvalidArgument("camera eye equals target".into()))?;
    let right = forward
        .cross(view.up)
        .try_normalize()
        .ok_or_else(|| VizError::InvalidArgument("camera up parallel to view".into()))?;
    let up = right.cross(forward);
    let tan_half = (view.fov_y * 0.5).tan() as f32;
    let aspect = width as f32 / height as f32;
    let extent = DVec3::new(p.dims[0] as f64, p.dims[1] as f64, p.dims[2] as f64) * p.spacing;
    let (clip_n, clip_o, clip_on) = match p.clip {
        Some((n, o)) => (n, o, 1.0f32),
        None => (DVec3::ZERO, 0.0, 0.0),
    };

    // Ten rows of four 32-bit words, in the shader's field order. `dims` is a uvec4, so its words
    // are stored as their bit patterns; `f32::from_bits` keeps them exactly.
    let dims = p.dims.map(|d| d as u32);
    let rows: [[f32; 4]; 10] = [
        xyz0(view.eye),
        xyz0(forward),
        xyz0(right),
        [up.x as f32, up.y as f32, up.z as f32, tan_half],
        xyz0(extent),
        xyz0(p.spacing),
        [dims[0], dims[1], dims[2], 0].map(f32::from_bits),
        [p.step as f32, p.density, p.window, p.level],
        [
            clip_n.x as f32,
            clip_n.y as f32,
            clip_n.z as f32,
            clip_o as f32,
        ],
        [width as f32, height as f32, aspect, clip_on],
    ];
    let mut out = Vec::with_capacity(PARAMS_BYTES);
    for row in rows {
        for c in row {
            out.extend_from_slice(&c.to_le_bytes());
        }
    }
    debug_assert_eq!(out.len(), PARAMS_BYTES);
    Ok(out)
}

fn xyz0(v: DVec3) -> [f32; 4] {
    [v.x as f32, v.y as f32, v.z as f32, 0.0]
}

/// Views a slice of plain `f32` arrays as bytes. The lookup table is `[[f32; 4]]`, which has no
/// padding.
fn flat_bytes(lut: &[[f32; 4]]) -> Vec<u8> {
    let mut out = Vec::with_capacity(lut.len() * 16);
    for entry in lut {
        for c in entry {
            out.extend_from_slice(&c.to_le_bytes());
        }
    }
    out
}
