// SPDX-License-Identifier: MIT OR Apache-2.0
//! Browser WebGPU view of a volume, called directly through `web-sys`. No `wgpu`: its shader
//! compiler (`naga`) depends on the Apache-only `codespan-reporting`, which the licence policy in
//! `deny.toml` rejects. The browser compiles the WGSL below itself.
//!
//! The volume is uploaded once as an `r32float` 3D texture. Each frame is a full-screen triangle
//! whose fragment shader casts one orthographic ray per pixel through the volume and keeps the
//! largest value on the ray (a maximum-intensity projection), mapped with window and level.
//!
//! Descriptors are built as plain JavaScript objects and then cast to the typed `web-sys` values.
//! The WebGPU bindings in `web-sys` are compiled only with `--cfg web_sys_unstable_apis`, which
//! `.cargo/config.toml` sets for the wasm target.
use crate::WebVolume;
use js_sys::{Array, Object, Reflect, Uint8Array};
use wasm_bindgen::prelude::*;
use wasm_bindgen::JsCast;
use wasm_bindgen_futures::JsFuture;
use web_sys::{
    GpuAdapter, GpuBindGroup, GpuBuffer, GpuCanvasConfiguration, GpuCanvasContext,
    GpuCommandEncoder, GpuDevice, GpuQueue, GpuRenderPipeline, GpuShaderModule, GpuTexture,
    HtmlCanvasElement,
};

/// Bytes of the uniform block: four `f32` settings, then `dims` and `size` as `vec4<f32>`.
const PARAMS_BYTES: u32 = 48;
/// Ray samples per pixel. Enough for the sample volumes; a larger volume needs more.
const STEPS: u32 = 256;

const SHADER: &str = r#"
struct Params {
    window: f32,
    level: f32,
    yaw: f32,
    pitch: f32,
    dims: vec4<f32>,
    size: vec4<f32>,
};

@group(0) @binding(0) var<uniform> params: Params;
@group(0) @binding(1) var volume: texture_3d<f32>;

struct VsOut {
    @builtin(position) pos: vec4<f32>,
    @location(0) ndc: vec2<f32>,
};

@vertex
fn vs(@builtin(vertex_index) i: u32) -> VsOut {
    var corners = array<vec2<f32>, 3>(
        vec2<f32>(-1.0, -1.0),
        vec2<f32>(3.0, -1.0),
        vec2<f32>(-1.0, 3.0),
    );
    var out: VsOut;
    out.pos = vec4<f32>(corners[i], 0.0, 1.0);
    out.ndc = corners[i];
    return out;
}

// Turns a vector by the yaw (about y) and then the pitch (about x).
fn turn(v: vec3<f32>) -> vec3<f32> {
    let cy = cos(params.yaw);
    let sy = sin(params.yaw);
    let cp = cos(params.pitch);
    let sp = sin(params.pitch);
    let a = vec3<f32>(cy * v.x + sy * v.z, v.y, -sy * v.x + cy * v.z);
    return vec3<f32>(a.x, cp * a.y - sp * a.z, sp * a.y + cp * a.z);
}

@fragment
fn fs(in: VsOut) -> @location(0) vec4<f32> {
    let aspect = params.size.x / params.size.y;
    let right = turn(vec3<f32>(1.0, 0.0, 0.0));
    let up = turn(vec3<f32>(0.0, 1.0, 0.0));
    let dir = turn(vec3<f32>(0.0, 0.0, 1.0));
    // The volume spans -0.5..0.5 on each axis. Start each ray outside it, on the near side.
    let plane = vec2<f32>(in.ndc.x * aspect, in.ndc.y) * 0.5;
    let origin = right * plane.x + up * plane.y - dir * 2.0;

    // Slab test against the box, keeping the part of the ray inside it.
    var t0 = -1.0e30;
    var t1 = 1.0e30;
    let safe = select(dir, vec3<f32>(1.0e-6), abs(dir) < vec3<f32>(1.0e-6));
    let ta = (vec3<f32>(-0.5) - origin) / safe;
    let tb = (vec3<f32>(0.5) - origin) / safe;
    t0 = max(t0, max(max(min(ta.x, tb.x), min(ta.y, tb.y)), min(ta.z, tb.z)));
    t1 = min(t1, min(min(max(ta.x, tb.x), max(ta.y, tb.y)), max(ta.z, tb.z)));
    if (t0 > t1) {
        return vec4<f32>(0.07, 0.07, 0.09, 1.0);
    }

    let dims = params.dims.xyz;
    let last = vec3<i32>(dims) - vec3<i32>(1);
    let dt = (t1 - t0) / f32(STEPS_PLACEHOLDER);
    var maxv = 0.0;
    for (var i = 0u; i < STEPS_PLACEHOLDER; i = i + 1u) {
        let t = t0 + (f32(i) + 0.5) * dt;
        let p = origin + dir * t + vec3<f32>(0.5);
        let idx = clamp(vec3<i32>(floor(p * dims)), vec3<i32>(0), last);
        maxv = max(maxv, textureLoad(volume, idx, 0).r);
    }
    let width = max(params.window, 1.0e-6);
    let g = clamp((maxv - (params.level - params.window * 0.5)) / width, 0.0, 1.0);
    return vec4<f32>(g, g, g, 1.0);
}
"#;

/// Builds a JavaScript object from key and value pairs, for a WebGPU descriptor.
fn object(pairs: &[(&str, JsValue)]) -> Result<Object, JsValue> {
    let o = Object::new();
    for (key, value) in pairs {
        Reflect::set(&o, &JsValue::from_str(key), value)?;
    }
    Ok(o)
}

fn js_array(items: &[JsValue]) -> Array {
    items.iter().cloned().collect()
}

fn no_webgpu(reason: &str) -> JsValue {
    JsValue::from_str(&format!("WebGPU is not available: {reason}"))
}

/// A volume drawn with WebGPU into a canvas. Create one per canvas; call `render` for each frame.
#[wasm_bindgen]
pub struct GpuVolumeView {
    device: GpuDevice,
    queue: GpuQueue,
    context: GpuCanvasContext,
    pipeline: GpuRenderPipeline,
    bind_group: GpuBindGroup,
    params: GpuBuffer,
    dims: [u32; 3],
    width: u32,
    height: u32,
}

#[wasm_bindgen]
impl GpuVolumeView {
    /// Gets a WebGPU device, uploads `volume` to the GPU and configures `canvas` for drawing.
    /// Rejects if the browser has no WebGPU or no adapter.
    pub async fn create(
        canvas: HtmlCanvasElement,
        volume: &WebVolume,
    ) -> Result<GpuVolumeView, JsValue> {
        let window = web_sys::window().ok_or_else(|| no_webgpu("no window"))?;
        let navigator = window.navigator();
        let gpu_value = Reflect::get(&navigator, &JsValue::from_str("gpu"))?;
        if gpu_value.is_undefined() || gpu_value.is_null() {
            return Err(no_webgpu("navigator.gpu is missing"));
        }
        let gpu: web_sys::Gpu = gpu_value.unchecked_into();

        let adapter_value = JsFuture::from(gpu.request_adapter()).await?;
        if adapter_value.is_null() || adapter_value.is_undefined() {
            return Err(no_webgpu("no adapter"));
        }
        let adapter: GpuAdapter = adapter_value.unchecked_into();
        let device: GpuDevice = JsFuture::from(adapter.request_device())
            .await?
            .unchecked_into();
        let queue = device.queue();
        let format = gpu.get_preferred_canvas_format();

        let context: GpuCanvasContext = canvas
            .get_context("webgpu")?
            .ok_or_else(|| no_webgpu("the canvas has no webgpu context"))?
            .unchecked_into();
        let config: GpuCanvasConfiguration = object(&[
            ("device", device.clone().into()),
            ("format", format.into()),
            ("alphaMode", "opaque".into()),
        ])?
        .unchecked_into();
        context.configure(&config)?;

        // Volume texture: one r32float value per voxel. TEXTURE_BINDING (4) | COPY_DST (2).
        let [nx, ny, nz] = volume.dims;
        let texture_desc: web_sys::GpuTextureDescriptor = object(&[
            (
                "size",
                js_array(&[(nx as u32).into(), (ny as u32).into(), (nz as u32).into()]).into(),
            ),
            ("dimension", "3d".into()),
            ("format", "r32float".into()),
            ("usage", 6u32.into()),
        ])?
        .unchecked_into();
        let texture: GpuTexture = device.create_texture(&texture_desc)?;
        let bytes: Vec<u8> = volume.data.iter().flat_map(|v| v.to_le_bytes()).collect();
        let destination: web_sys::GpuTexelCopyTextureInfo =
            object(&[("texture", texture.clone().into())])?.unchecked_into();
        let layout: web_sys::GpuTexelCopyBufferLayout = object(&[
            ("bytesPerRow", ((nx * 4) as u32).into()),
            ("rowsPerImage", (ny as u32).into()),
        ])?
        .unchecked_into();
        let size = [
            js_sys::Number::from(nx as f64),
            js_sys::Number::from(ny as f64),
            js_sys::Number::from(nz as f64),
        ];
        queue.write_texture_with_u8_array_and_u32_sequence(
            &destination,
            &Uint8Array::from(bytes.as_slice()),
            &layout,
            &size,
        )?;

        // Uniform block, written on every frame.
        let params_desc: web_sys::GpuBufferDescriptor = object(&[
            ("size", PARAMS_BYTES.into()),
            ("usage", 72u32.into()), // UNIFORM (64) | COPY_DST (8)
        ])?
        .unchecked_into();
        let params: GpuBuffer = device.create_buffer(&params_desc)?;

        let module_desc: web_sys::GpuShaderModuleDescriptor = object(&[(
            "code",
            SHADER
                .replace("STEPS_PLACEHOLDER", &STEPS.to_string())
                .into(),
        )])?
        .unchecked_into();
        let module: GpuShaderModule = device.create_shader_module(&module_desc);

        let vertex = object(&[
            ("module", module.clone().into()),
            ("entryPoint", "vs".into()),
        ])?;
        let fragment = object(&[
            ("module", module.into()),
            ("entryPoint", "fs".into()),
            (
                "targets",
                js_array(&[object(&[("format", format.into())])?.into()]).into(),
            ),
        ])?;
        let pipeline_desc: web_sys::GpuRenderPipelineDescriptor = object(&[
            ("layout", "auto".into()),
            ("vertex", vertex.into()),
            ("fragment", fragment.into()),
            (
                "primitive",
                object(&[("topology", "triangle-list".into())])?.into(),
            ),
        ])?
        .unchecked_into();
        let pipeline: GpuRenderPipeline = device.create_render_pipeline(&pipeline_desc)?;

        let view = texture.create_view()?;
        let bind_layout = pipeline.get_bind_group_layout(0);
        let entries = js_array(&[
            object(&[
                ("binding", 0u32.into()),
                (
                    "resource",
                    object(&[("buffer", params.clone().into())])?.into(),
                ),
            ])?
            .into(),
            object(&[("binding", 1u32.into()), ("resource", view.into())])?.into(),
        ]);
        let bind_desc: web_sys::GpuBindGroupDescriptor =
            object(&[("layout", bind_layout.into()), ("entries", entries.into())])?
                .unchecked_into();
        let bind_group: GpuBindGroup = device.create_bind_group(&bind_desc);

        Ok(GpuVolumeView {
            device,
            queue,
            context,
            pipeline,
            bind_group,
            params,
            dims: [nx as u32, ny as u32, nz as u32],
            width: canvas.width(),
            height: canvas.height(),
        })
    }

    /// Draws the volume with the given window width and centre (level), both in the volume's
    /// normalised `0..=1` range, and the view turned by `yaw` and `pitch` (radians).
    pub fn render(&self, window: f32, level: f32, yaw: f32, pitch: f32) -> Result<(), JsValue> {
        let [nx, ny, nz] = self.dims;
        let floats = [
            window,
            level,
            yaw,
            pitch,
            nx as f32,
            ny as f32,
            nz as f32,
            0.0,
            self.width as f32,
            self.height as f32,
            0.0,
            0.0,
        ];
        let bytes: Vec<u8> = floats.iter().flat_map(|v| v.to_le_bytes()).collect();
        self.queue.write_buffer_with_u32_and_u8_array(
            &self.params,
            0,
            &Uint8Array::from(bytes.as_slice()),
        )?;

        let view = self.context.get_current_texture()?.create_view()?;
        let attachment = object(&[
            ("view", view.into()),
            ("loadOp", "clear".into()),
            ("storeOp", "store".into()),
            (
                "clearValue",
                object(&[
                    ("r", 0.0f64.into()),
                    ("g", 0.0f64.into()),
                    ("b", 0.0f64.into()),
                    ("a", 1.0f64.into()),
                ])?
                .into(),
            ),
        ])?;
        let pass_desc: web_sys::GpuRenderPassDescriptor =
            object(&[("colorAttachments", js_array(&[attachment.into()]).into())])?
                .unchecked_into();

        let encoder: GpuCommandEncoder = self.device.create_command_encoder();
        let pass = encoder.begin_render_pass(&pass_desc)?;
        pass.set_pipeline(&self.pipeline);
        pass.set_bind_group(0, Some(&self.bind_group));
        pass.draw(3);
        pass.end();
        self.queue.submit(&[encoder.finish()]);
        Ok(())
    }
}
