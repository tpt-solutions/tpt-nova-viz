// SPDX-License-Identifier: MIT OR Apache-2.0
//! Optional Vulkan compute path for volume rendering, through `ash`. It is a port of the CPU
//! raycaster in `tpt-nova-viz-soft` and must produce the same pixels, within one 8-bit step.
//!
//! The Vulkan loader is opened at run time, so the crate builds without a GPU. [`GpuContext::new`]
//! returns `VizError::Unsupported` when there is no loader, or no device with a compute queue
//! that can sample 3D `R32_SFLOAT` images.
//!
//! The volume is stored as a 3D image in device-local memory. The kernel reads it with
//! `texelFetch` and interpolates trilinearly itself, because the hardware filter's weights are
//! too coarse to match the CPU exactly. The kernel is `shaders/volume.comp`, and
//! `shaders/volume.comp.spv` is the checked-in build.
//! Recompile it with the command at the top of that file when the GLSL changes.
use ash::{vk, Device, Entry, Instance};
use std::ffi::CStr;
use std::io::Cursor;
use std::sync::Arc;
use tpt_nova_viz_core::{DVec3, RgbaImage, VizError, VizResult};
use tpt_nova_viz_soft::{RayView, RaycastParams};

const SPIRV: &[u8] = include_bytes!("../shaders/volume.comp.spv");
/// Threads per workgroup side. Must match `local_size_x/y` in the shader.
const LOCAL: u32 = 8;
/// Size of the uniform block: ten vec4s.
const PARAMS_BYTES: usize = 10 * 16;
/// How long a submitted job may run before the call gives up (30 s). A hung or lost device then
/// returns an error instead of blocking the thread forever.
const GPU_TIMEOUT_NS: u64 = 30_000_000_000;
/// Host-visible, host-coherent memory. `allocate` only picks a memory type that has every flag in
/// this set, so CPU writes need no explicit flush before the GPU reads them.
const HOST: vk::MemoryPropertyFlags = vk::MemoryPropertyFlags::from_raw(
    vk::MemoryPropertyFlags::HOST_VISIBLE.as_raw()
        | vk::MemoryPropertyFlags::HOST_COHERENT.as_raw(),
);
const COLOR_RANGE: vk::ImageSubresourceRange = vk::ImageSubresourceRange {
    aspect_mask: vk::ImageAspectFlags::COLOR,
    base_mip_level: 0,
    level_count: 1,
    base_array_layer: 0,
    layer_count: 1,
};

/// A Vulkan device with the volume pipeline built on it.
pub struct GpuContext {
    _entry: Entry,
    instance: Instance,
    device: Device,
    queue: vk::Queue,
    memory: vk::PhysicalDeviceMemoryProperties,
    max_dim: u32,
    sampler: vk::Sampler,
    set_layout: vk::DescriptorSetLayout,
    pipeline_layout: vk::PipelineLayout,
    pipeline: vk::Pipeline,
    shader: vk::ShaderModule,
    pool: vk::DescriptorPool,
    command_pool: vk::CommandPool,
    device_name: String,
}

/// A volume on the device: a 3D image in device-local memory, sampled through the context's
/// sampler. It holds the context, so the device outlives every volume on it.
pub struct GpuVolume {
    ctx: Arc<GpuContext>,
    image: vk::Image,
    memory: vk::DeviceMemory,
    view: vk::ImageView,
    dims: [usize; 3],
    spacing: DVec3,
    len: usize,
}

/// A buffer and its memory, freed on drop. Null handles are allowed, so a partly built value
/// cleans up whatever it holds.
struct Buf<'a> {
    ctx: &'a GpuContext,
    buffer: vk::Buffer,
    memory: vk::DeviceMemory,
}

impl Buf<'_> {
    fn write(&self, bytes: &[u8]) -> VizResult<()> {
        self.ctx.write(self.memory, bytes)
    }

    fn read(&self, len: usize) -> VizResult<Vec<u8>> {
        self.ctx.read(self.memory, len)
    }
}

impl Drop for Buf<'_> {
    fn drop(&mut self) {
        self.ctx.free_buffer(self.buffer, self.memory);
    }
}

/// A device that can run the kernel, as found by [`GpuContext::build`].
struct Candidate {
    pd: vk::PhysicalDevice,
    qf: u32,
    discrete: bool,
    name: String,
    max_dim: u32,
}

fn unsupported<E: std::fmt::Debug>(what: &'static str) -> impl FnOnce(E) -> VizError {
    move |e| VizError::Unsupported(format!("{what}: {e:?}"))
}

fn map_vk<E: std::fmt::Debug>(e: E) -> VizError {
    VizError::Unsupported(format!("Vulkan: {e:?}"))
}

/// What a failed fence wait means. A timeout leaves the GPU still using the command buffer and the
/// fence, so they must not be freed; the flag is true for that case and for no other.
fn fence_failure(e: vk::Result) -> (VizError, bool) {
    if e == vk::Result::TIMEOUT {
        let err = VizError::Unsupported(format!(
            "GPU did not finish within {} s",
            GPU_TIMEOUT_NS / 1_000_000_000
        ));
        (err, true)
    } else {
        (map_vk(e), false)
    }
}

impl GpuContext {
    /// Opens the Vulkan loader and creates a device with a compute queue. A discrete GPU is
    /// preferred over an integrated one.
    pub fn new() -> VizResult<Arc<Self>> {
        let entry = unsafe { Entry::load() }.map_err(unsupported("Vulkan loader"))?;
        let app = vk::ApplicationInfo::default().api_version(vk::API_VERSION_1_0);
        // macOS has no native Vulkan driver: devices appear only through MoltenVK, and only when
        // the instance opts in to portability enumeration.
        #[cfg(target_os = "macos")]
        let (extensions, flags) = (
            vec![
                vk::KHR_PORTABILITY_ENUMERATION_NAME.as_ptr(),
                vk::KHR_GET_PHYSICAL_DEVICE_PROPERTIES2_NAME.as_ptr(),
            ],
            vk::InstanceCreateFlags::ENUMERATE_PORTABILITY_KHR,
        );
        #[cfg(not(target_os = "macos"))]
        let (extensions, flags): (Vec<*const std::ffi::c_char>, _) =
            (Vec::new(), vk::InstanceCreateFlags::empty());
        let info = vk::InstanceCreateInfo::default()
            .application_info(&app)
            .enabled_extension_names(&extensions)
            .flags(flags);
        let instance = unsafe { entry.create_instance(&info, None) }
            .map_err(unsupported("create instance"))?;

        match Self::build(entry, instance) {
            Ok(ctx) => Ok(Arc::new(ctx)),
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
        let mut best: Option<Candidate> = None;
        for pd in pdevs {
            let props = unsafe { instance.get_physical_device_properties(pd) };
            let families = unsafe { instance.get_physical_device_queue_family_properties(pd) };
            let Some(q) = families
                .iter()
                .position(|f| f.queue_flags.contains(vk::QueueFlags::COMPUTE))
            else {
                continue;
            };
            // The volume is an R32_SFLOAT 3D image read with texelFetch. Sampling is optional for
            // a format in Vulkan, so skip devices that do not support it.
            let format = unsafe {
                instance.get_physical_device_format_properties(pd, vk::Format::R32_SFLOAT)
            };
            if !format
                .optimal_tiling_features
                .contains(vk::FormatFeatureFlags::SAMPLED_IMAGE)
            {
                continue;
            }
            let discrete = props.device_type == vk::PhysicalDeviceType::DISCRETE_GPU;
            let candidate = Candidate {
                pd,
                qf: q as u32,
                discrete,
                name: unsafe { CStr::from_ptr(props.device_name.as_ptr()) }
                    .to_string_lossy()
                    .into_owned(),
                max_dim: props.limits.max_image_dimension3_d,
            };
            if best.as_ref().is_none_or(|b| discrete && !b.discrete) {
                best = Some(candidate);
            }
        }
        let Some(best) = best else {
            let err = VizError::Unsupported(
                "no Vulkan device with a compute queue and sampled 3D R32_SFLOAT images".into(),
            );
            return Err(Box::new((entry, instance, err)));
        };

        let priorities = [1.0f32];
        let queue_info = vk::DeviceQueueCreateInfo::default()
            .queue_family_index(best.qf)
            .queue_priorities(&priorities);
        let dev_info =
            vk::DeviceCreateInfo::default().queue_create_infos(std::slice::from_ref(&queue_info));
        let device = tryv!(
            unsafe { instance.create_device(best.pd, &dev_info, None) },
            "create device"
        );
        let queue = unsafe { device.get_device_queue(best.qf, 0) };
        let memory = unsafe { instance.get_physical_device_memory_properties(best.pd) };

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
            binding(1, vk::DescriptorType::COMBINED_IMAGE_SAMPLER),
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
                ty: vk::DescriptorType::COMBINED_IMAGE_SAMPLER,
                descriptor_count: 1,
            },
            vk::DescriptorPoolSize {
                ty: vk::DescriptorType::STORAGE_BUFFER,
                descriptor_count: 2,
            },
        ];
        let pool_info = vk::DescriptorPoolCreateInfo::default()
            .max_sets(1)
            .pool_sizes(&pool_sizes);
        let pool = tryv!(
            unsafe { device.create_descriptor_pool(&pool_info, None) },
            "descriptor pool"
        );
        // The shader reads with texelFetch, so this sampler is only there to satisfy the descriptor
        // type. Nearest filtering and clamp-to-edge keep it cheap and inert.
        let sampler_info = vk::SamplerCreateInfo::default()
            .mag_filter(vk::Filter::NEAREST)
            .min_filter(vk::Filter::NEAREST)
            .mipmap_mode(vk::SamplerMipmapMode::NEAREST)
            .address_mode_u(vk::SamplerAddressMode::CLAMP_TO_EDGE)
            .address_mode_v(vk::SamplerAddressMode::CLAMP_TO_EDGE)
            .address_mode_w(vk::SamplerAddressMode::CLAMP_TO_EDGE)
            .min_lod(0.0)
            .max_lod(0.0);
        let sampler = tryv!(
            unsafe { device.create_sampler(&sampler_info, None) },
            "sampler"
        );
        let cmd_info = vk::CommandPoolCreateInfo::default()
            .queue_family_index(best.qf)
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
            max_dim: best.max_dim,
            sampler,
            set_layout,
            pipeline_layout,
            pipeline,
            shader,
            pool,
            command_pool,
            device_name: best.name,
        })
    }

    /// The name the driver reports for the chosen device.
    pub fn device_name(&self) -> &str {
        &self.device_name
    }

    /// Copies a volume to the device, as a 3D image in device-local memory. `data` holds
    /// `dims[0] * dims[1] * dims[2]` samples, x fastest, as for `RaycastParams`.
    pub fn upload(
        self: &Arc<Self>,
        dims: [usize; 3],
        spacing: DVec3,
        data: &[f32],
    ) -> VizResult<GpuVolume> {
        let count = dims.iter().product::<usize>();
        if count == 0 || data.len() != count {
            return Err(VizError::InvalidArgument(format!(
                "volume has {} samples but its dimensions need {count}",
                data.len()
            )));
        }
        let max = self.max_dim as usize;
        if dims.iter().any(|&d| d > max) {
            return Err(VizError::Unsupported(format!(
                "volume dimensions {dims:?} exceed the device limit of {max} per axis"
            )));
        }
        // SAFETY: f32 has no padding and every bit pattern is a valid byte, so the samples can
        // be viewed as bytes. The slice covers exactly `data`.
        let bytes = unsafe {
            std::slice::from_raw_parts(data.as_ptr().cast::<u8>(), std::mem::size_of_val(data))
        };
        let d = &self.device;

        // Fields start null and are filled in as the resources are created, so the `?`s below
        // free exactly what exists.
        let mut vol = GpuVolume {
            ctx: Arc::clone(self),
            image: vk::Image::null(),
            memory: vk::DeviceMemory::null(),
            view: vk::ImageView::null(),
            dims,
            spacing,
            len: data.len(),
        };
        let extent = vk::Extent3D {
            width: dims[0] as u32,
            height: dims[1] as u32,
            depth: dims[2] as u32,
        };
        let image_info = vk::ImageCreateInfo::default()
            .image_type(vk::ImageType::TYPE_3D)
            .format(vk::Format::R32_SFLOAT)
            .extent(extent)
            .mip_levels(1)
            .array_layers(1)
            .samples(vk::SampleCountFlags::TYPE_1)
            .tiling(vk::ImageTiling::OPTIMAL)
            .usage(vk::ImageUsageFlags::SAMPLED | vk::ImageUsageFlags::TRANSFER_DST)
            .sharing_mode(vk::SharingMode::EXCLUSIVE)
            .initial_layout(vk::ImageLayout::UNDEFINED);
        vol.image = unsafe { d.create_image(&image_info, None) }.map_err(map_vk)?;
        let req = unsafe { d.get_image_memory_requirements(vol.image) };
        vol.memory = self.allocate(req, vk::MemoryPropertyFlags::DEVICE_LOCAL)?;
        unsafe { d.bind_image_memory(vol.image, vol.memory, 0) }.map_err(map_vk)?;
        let view_info = vk::ImageViewCreateInfo::default()
            .image(vol.image)
            .view_type(vk::ImageViewType::TYPE_3D)
            .format(vk::Format::R32_SFLOAT)
            .subresource_range(COLOR_RANGE);
        vol.view = unsafe { d.create_image_view(&view_info, None) }.map_err(map_vk)?;

        let staging = self.buffer(bytes.len() as u64, vk::BufferUsageFlags::TRANSFER_SRC, HOST)?;
        staging.write(bytes)?;
        let image = vol.image;
        self.submit_once(|cb| unsafe {
            let to_copy = vk::ImageMemoryBarrier::default()
                .old_layout(vk::ImageLayout::UNDEFINED)
                .new_layout(vk::ImageLayout::TRANSFER_DST_OPTIMAL)
                .src_queue_family_index(vk::QUEUE_FAMILY_IGNORED)
                .dst_queue_family_index(vk::QUEUE_FAMILY_IGNORED)
                .image(image)
                .subresource_range(COLOR_RANGE)
                .src_access_mask(vk::AccessFlags::empty())
                .dst_access_mask(vk::AccessFlags::TRANSFER_WRITE);
            d.cmd_pipeline_barrier(
                cb,
                vk::PipelineStageFlags::TOP_OF_PIPE,
                vk::PipelineStageFlags::TRANSFER,
                vk::DependencyFlags::empty(),
                &[],
                &[],
                &[to_copy],
            );
            let region = vk::BufferImageCopy {
                buffer_offset: 0,
                buffer_row_length: 0,
                buffer_image_height: 0,
                image_subresource: vk::ImageSubresourceLayers {
                    aspect_mask: vk::ImageAspectFlags::COLOR,
                    mip_level: 0,
                    base_array_layer: 0,
                    layer_count: 1,
                },
                image_offset: vk::Offset3D::default(),
                image_extent: extent,
            };
            d.cmd_copy_buffer_to_image(
                cb,
                staging.buffer,
                image,
                vk::ImageLayout::TRANSFER_DST_OPTIMAL,
                &[region],
            );
            let to_sample = vk::ImageMemoryBarrier::default()
                .old_layout(vk::ImageLayout::TRANSFER_DST_OPTIMAL)
                .new_layout(vk::ImageLayout::SHADER_READ_ONLY_OPTIMAL)
                .src_queue_family_index(vk::QUEUE_FAMILY_IGNORED)
                .dst_queue_family_index(vk::QUEUE_FAMILY_IGNORED)
                .image(image)
                .subresource_range(COLOR_RANGE)
                .src_access_mask(vk::AccessFlags::TRANSFER_WRITE)
                .dst_access_mask(vk::AccessFlags::SHADER_READ);
            d.cmd_pipeline_barrier(
                cb,
                vk::PipelineStageFlags::TRANSFER,
                vk::PipelineStageFlags::COMPUTE_SHADER,
                vk::DependencyFlags::empty(),
                &[],
                &[],
                &[to_sample],
            );
        })?;
        Ok(vol)
    }

    /// Renders `vol` through `view` into a `width` x `height` image, as `SoftRenderer::render_volume`
    /// does. `params` supplies the window, level, step, density, clip plane and lookup table. Its
    /// `dims`, `spacing` and `data` must be the ones `vol` was uploaded with.
    pub fn render_volume(
        &self,
        vol: &GpuVolume,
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

        // The uniform and lookup table are small and rewritten per call, so they stay host-visible.
        // The output is written only by the GPU, so it lives in device-local memory and is copied
        // into a host-visible readback buffer.
        let uniform_buf = self.buffer(
            uniform.len() as u64,
            vk::BufferUsageFlags::UNIFORM_BUFFER,
            HOST,
        )?;
        uniform_buf.write(&uniform)?;
        let lut_buf = self.buffer(
            lut_bytes.len() as u64,
            vk::BufferUsageFlags::STORAGE_BUFFER,
            HOST,
        )?;
        lut_buf.write(&lut_bytes)?;
        let out_buf = self.buffer(
            out_len,
            vk::BufferUsageFlags::STORAGE_BUFFER | vk::BufferUsageFlags::TRANSFER_SRC,
            vk::MemoryPropertyFlags::DEVICE_LOCAL,
        )?;
        let readback = self.buffer(out_len, vk::BufferUsageFlags::TRANSFER_DST, HOST)?;

        self.run_kernel(
            vol,
            [
                (&uniform_buf, uniform.len() as u64),
                (&lut_buf, lut_bytes.len() as u64),
                (&out_buf, out_len),
            ],
            &readback,
            width,
            height,
        )?;
        let floats = readback.read(out_len as usize)?;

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

    /// Binds the volume image, the uniform block, the lookup table and the output, runs one
    /// workgroup grid over the image, then copies the output to `readback`. It waits for the
    /// work to finish. `bufs` holds the uniform, lookup table and output with their byte lengths.
    fn run_kernel(
        &self,
        vol: &GpuVolume,
        bufs: [(&Buf<'_>, u64); 3],
        readback: &Buf<'_>,
        width: u32,
        height: u32,
    ) -> VizResult<()> {
        let d = &self.device;
        let [(uniform, uniform_len), (lut, lut_len), (out, out_len)] = bufs;
        unsafe { d.reset_descriptor_pool(self.pool, vk::DescriptorPoolResetFlags::empty()) }
            .map_err(map_vk)?;
        let set_layouts = [self.set_layout];
        let alloc = vk::DescriptorSetAllocateInfo::default()
            .descriptor_pool(self.pool)
            .set_layouts(&set_layouts);
        let set = unsafe { d.allocate_descriptor_sets(&alloc) }.map_err(map_vk)?[0];

        let uniform_info = [vk::DescriptorBufferInfo {
            buffer: uniform.buffer,
            offset: 0,
            range: uniform_len,
        }];
        let image_info = [vk::DescriptorImageInfo {
            sampler: self.sampler,
            image_view: vol.view,
            image_layout: vk::ImageLayout::SHADER_READ_ONLY_OPTIMAL,
        }];
        let lut_info = [vk::DescriptorBufferInfo {
            buffer: lut.buffer,
            offset: 0,
            range: lut_len,
        }];
        let out_info = [vk::DescriptorBufferInfo {
            buffer: out.buffer,
            offset: 0,
            range: out_len,
        }];
        let writes = [
            vk::WriteDescriptorSet::default()
                .dst_set(set)
                .dst_binding(0)
                .descriptor_type(vk::DescriptorType::UNIFORM_BUFFER)
                .buffer_info(&uniform_info),
            vk::WriteDescriptorSet::default()
                .dst_set(set)
                .dst_binding(1)
                .descriptor_type(vk::DescriptorType::COMBINED_IMAGE_SAMPLER)
                .image_info(&image_info),
            vk::WriteDescriptorSet::default()
                .dst_set(set)
                .dst_binding(2)
                .descriptor_type(vk::DescriptorType::STORAGE_BUFFER)
                .buffer_info(&lut_info),
            vk::WriteDescriptorSet::default()
                .dst_set(set)
                .dst_binding(3)
                .descriptor_type(vk::DescriptorType::STORAGE_BUFFER)
                .buffer_info(&out_info),
        ];
        unsafe { d.update_descriptor_sets(&writes, &[]) };

        let sets = [set];
        self.submit_once(|cb| unsafe {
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

            let to_read = vk::BufferMemoryBarrier::default()
                .src_access_mask(vk::AccessFlags::SHADER_WRITE)
                .dst_access_mask(vk::AccessFlags::TRANSFER_READ)
                .src_queue_family_index(vk::QUEUE_FAMILY_IGNORED)
                .dst_queue_family_index(vk::QUEUE_FAMILY_IGNORED)
                .buffer(out.buffer)
                .offset(0)
                .size(out_len);
            d.cmd_pipeline_barrier(
                cb,
                vk::PipelineStageFlags::COMPUTE_SHADER,
                vk::PipelineStageFlags::TRANSFER,
                vk::DependencyFlags::empty(),
                &[],
                &[to_read],
                &[],
            );
            let copy = vk::BufferCopy {
                src_offset: 0,
                dst_offset: 0,
                size: out_len,
            };
            d.cmd_copy_buffer(cb, out.buffer, readback.buffer, &[copy]);

            let to_host = vk::BufferMemoryBarrier::default()
                .src_access_mask(vk::AccessFlags::TRANSFER_WRITE)
                .dst_access_mask(vk::AccessFlags::HOST_READ)
                .src_queue_family_index(vk::QUEUE_FAMILY_IGNORED)
                .dst_queue_family_index(vk::QUEUE_FAMILY_IGNORED)
                .buffer(readback.buffer)
                .offset(0)
                .size(out_len);
            d.cmd_pipeline_barrier(
                cb,
                vk::PipelineStageFlags::TRANSFER,
                vk::PipelineStageFlags::HOST,
                vk::DependencyFlags::empty(),
                &[],
                &[to_host],
                &[],
            );
        })
    }

    /// Records one command buffer with `record`, submits it, and waits for it to finish.
    fn submit_once(&self, record: impl FnOnce(vk::CommandBuffer)) -> VizResult<()> {
        let d = &self.device;
        let cb_alloc = vk::CommandBufferAllocateInfo::default()
            .command_pool(self.command_pool)
            .level(vk::CommandBufferLevel::PRIMARY)
            .command_buffer_count(1);
        let cb = unsafe { d.allocate_command_buffers(&cb_alloc) }.map_err(map_vk)?[0];
        // Set when the GPU may still be using `cb` or the fence after a timeout. Those objects are
        // then leaked rather than destroyed while work is pending, which Vulkan forbids.
        let mut leaked = false;
        let run = (|| -> VizResult<()> {
            let begin = vk::CommandBufferBeginInfo::default()
                .flags(vk::CommandBufferUsageFlags::ONE_TIME_SUBMIT);
            unsafe { d.begin_command_buffer(cb, &begin) }.map_err(map_vk)?;
            record(cb);
            unsafe { d.end_command_buffer(cb) }.map_err(map_vk)?;

            let fence =
                unsafe { d.create_fence(&vk::FenceCreateInfo::default(), None) }.map_err(map_vk)?;
            let cbs = [cb];
            let submit = vk::SubmitInfo::default().command_buffers(&cbs);
            let result = unsafe { d.queue_submit(self.queue, &[submit], fence) }
                .map_err(map_vk)
                .and_then(|()| {
                    unsafe { d.wait_for_fences(&[fence], true, GPU_TIMEOUT_NS) }.map_err(|e| {
                        let (err, pending) = fence_failure(e);
                        leaked = pending;
                        err
                    })
                });
            if !leaked {
                unsafe { d.destroy_fence(fence, None) };
            }
            result
        })();
        if !leaked {
            unsafe { d.free_command_buffers(self.command_pool, &[cb]) };
        }
        run
    }

    /// Picks a memory type that `req` allows and that has every flag in `want`.
    fn allocate(
        &self,
        req: vk::MemoryRequirements,
        want: vk::MemoryPropertyFlags,
    ) -> VizResult<vk::DeviceMemory> {
        let index = (0..self.memory.memory_type_count)
            .find(|&i| {
                req.memory_type_bits & (1 << i) != 0
                    && self.memory.memory_types[i as usize]
                        .property_flags
                        .contains(want)
            })
            .ok_or_else(|| VizError::Unsupported(format!("no memory type with flags {want:?}")))?;
        let alloc = vk::MemoryAllocateInfo::default()
            .allocation_size(req.size)
            .memory_type_index(index);
        unsafe { self.device.allocate_memory(&alloc, None) }.map_err(map_vk)
    }

    /// Creates a buffer and binds memory of the requested kind to it.
    fn buffer(
        &self,
        size: u64,
        usage: vk::BufferUsageFlags,
        want: vk::MemoryPropertyFlags,
    ) -> VizResult<Buf<'_>> {
        let info = vk::BufferCreateInfo::default()
            .size(size.max(4))
            .usage(usage)
            .sharing_mode(vk::SharingMode::EXCLUSIVE);
        let buffer = unsafe { self.device.create_buffer(&info, None) }.map_err(map_vk)?;
        let mut buf = Buf {
            ctx: self,
            buffer,
            memory: vk::DeviceMemory::null(),
        };
        let req = unsafe { self.device.get_buffer_memory_requirements(buffer) };
        buf.memory = self.allocate(req, want)?;
        unsafe { self.device.bind_buffer_memory(buffer, buf.memory, 0) }.map_err(map_vk)?;
        Ok(buf)
    }

    fn free_buffer(&self, buffer: vk::Buffer, memory: vk::DeviceMemory) {
        unsafe {
            self.device.destroy_buffer(buffer, None);
            self.device.free_memory(memory, None);
        }
    }

    fn write(&self, memory: vk::DeviceMemory, bytes: &[u8]) -> VizResult<()> {
        unsafe {
            let ptr = self
                .device
                .map_memory(memory, 0, bytes.len() as u64, vk::MemoryMapFlags::empty())
                .map_err(map_vk)?;
            std::ptr::copy_nonoverlapping(bytes.as_ptr(), ptr.cast::<u8>(), bytes.len());
            self.device.unmap_memory(memory);
        }
        Ok(())
    }

    fn read(&self, memory: vk::DeviceMemory, len: usize) -> VizResult<Vec<u8>> {
        let mut out = vec![0u8; len];
        unsafe {
            let ptr = self
                .device
                .map_memory(memory, 0, len as u64, vk::MemoryMapFlags::empty())
                .map_err(map_vk)?;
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
            self.device.destroy_sampler(self.sampler, None);
            self.device.destroy_device(None);
            self.instance.destroy_instance(None);
        }
    }
}

impl Drop for GpuVolume {
    fn drop(&mut self) {
        // SAFETY: the context outlives the volume, and null handles are ignored by these calls.
        unsafe {
            self.ctx.device.destroy_image_view(self.view, None);
            self.ctx.device.destroy_image(self.image, None);
            self.ctx.device.free_memory(self.memory, None);
        }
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

#[cfg(test)]
mod fence_tests {
    use super::*;

    #[test]
    fn a_fence_timeout_names_the_wait_and_keeps_the_objects_alive() {
        let (err, pending) = fence_failure(vk::Result::TIMEOUT);
        assert!(
            pending,
            "the GPU may still use the command buffer, so it must not be freed"
        );
        let text = err.to_string();
        assert!(text.contains("did not finish within 30 s"), "got: {text}");
    }

    #[test]
    fn other_fence_errors_are_returned_and_the_objects_are_freed() {
        let (err, pending) = fence_failure(vk::Result::ERROR_DEVICE_LOST);
        assert!(
            !pending,
            "a lost device is not pending work, so the objects are freed"
        );
        assert!(err.to_string().contains("DEVICE_LOST"), "got: {err}");
    }
}
