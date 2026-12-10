//! wgpu の描画(3D はメッシュ共有のインスタンシング、2D は図面と文字)。窓にもオフスクリーンにも描ける。

mod cull;
mod scene;
mod ui;

pub use cull::MIN_PX;
pub use scene::{Scene, SceneItem, gpu_geometry};
pub use ui::{DrawingPalette, FONT_ENV, FONTS, Text, UiVertex, Xform2, linear};

use std::collections::HashMap;

use bytemuck::Zeroable;
use daidalos_core::ElementId;
use daidalos_geom::{Lod, MeshKey, MeshLibrary};
use daidalos_view::{Drawing, Frustum, Style, ViewState};
use glam::DVec3;
use wgpu::util::DeviceExt;

#[derive(Debug, thiserror::Error)]
pub enum RenderError {
    #[error("GPU のアダプタがありません: {0}")]
    NoAdapter(#[from] wgpu::RequestAdapterError),
    #[error("GPU のデバイスを作れません: {0}")]
    Device(#[from] wgpu::RequestDeviceError),
    #[error("PNG を書けません: {0}")]
    Png(String),
}

pub type Result<T, E = RenderError> = std::result::Result<T, E>;

pub struct Gpu {
    pub instance: wgpu::Instance,
    pub adapter: wgpu::Adapter,
    pub device: wgpu::Device,
    pub queue: wgpu::Queue,
}

impl Gpu {
    /// 窓に描くときは `surface` を渡す
    pub fn new(instance: wgpu::Instance, surface: Option<&wgpu::Surface<'_>>) -> Result<Gpu> {
        let adapter = pollster::block_on(instance.request_adapter(&wgpu::RequestAdapterOptions {
            power_preference: wgpu::PowerPreference::HighPerformance,
            compatible_surface: surface,
            force_fallback_adapter: false,
            apply_limit_buckets: false,
        }))?;
        // GPU 側のカリング(間接描画で first_instance を使う)に要る。なければ CPU の経路で描く
        let (device, queue) = pollster::block_on(adapter.request_device(&wgpu::DeviceDescriptor {
            required_features: adapter.features() & wgpu::Features::INDIRECT_FIRST_INSTANCE,
            ..Default::default()
        }))?;
        Ok(Gpu {
            instance,
            adapter,
            device,
            queue,
        })
    }

    /// 窓なし(テスト・スクリプト・ベンチ)。GPU がなければ `Err`
    pub fn headless() -> Result<Gpu> {
        Gpu::new(
            wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle_from_env()),
            None,
        )
    }
}

/// ピクセルの矩形(左上原点)
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Rect {
    pub x: f32,
    pub y: f32,
    pub w: f32,
    pub h: f32,
}

impl Rect {
    pub fn contains(&self, p: [f64; 2]) -> bool {
        (self.x as f64..(self.x + self.w) as f64).contains(&p[0])
            && (self.y as f64..(self.y + self.h) as f64).contains(&p[1])
    }
}

/// 2D 図面のビュー
pub struct Sheet<'a> {
    pub drawing: &'a Drawing,
    pub rect: Rect,
    pub xform: Xform2,
    pub palette: ui::DrawingPalette,
}

/// 1 フレームに描くもの
pub struct Frame<'a> {
    pub scene: &'a Scene,
    pub library: &'a MeshLibrary,
    pub view: &'a ViewState,
    /// 3D を描く範囲。`None` なら 3D なし
    pub view3d: Option<Rect>,
    pub sheet: Option<Sheet<'a>>,
    /// 2 枚目の図面(構造の軸組図 + 伏図のように 2 枚並べるとき)
    pub sheet2: Option<Sheet<'a>>,
    /// 重ね表示(ピクセル座標)
    pub overlay: Option<&'a Drawing>,
}

/// 直前のフレームの数
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Stats {
    pub drawn: usize,
    pub culled: usize,
    pub boxed: usize,
    pub draw_calls: usize,
    pub triangles: usize,
    /// 段ごとの時間(ms)。prepare = カリング・LOD・インスタンス作り、upload = バッファ書き込み、
    /// encode = コマンド記録と submit、gpu = `wait` での待ち(GPU が終わるまでの残り)
    pub prepare_ms: f64,
    pub upload_ms: f64,
    pub encode_ms: f64,
    pub gpu_ms: f64,
}

#[repr(C)]
#[derive(Clone, Copy, bytemuck::Pod, bytemuck::Zeroable)]
struct Globals {
    view_proj: [[f32; 4]; 4],
    eye: [f32; 4],
    clip_min: [f32; 4],
    clip_max: [f32; 4],
    face: [f32; 4],
    edge: [f32; 4],
    selected: [f32; 4],
    ground: [f32; 4],
    /// 太陽の向き(xyz)と有効(w = 1)。無効なら既定の向き
    sun: [f32; 4],
    /// 太陽から見た射影(影のマップ)
    light_vp: [[f32; 4]; 4],
    /// x: 影を使う(1)、y: 法線方向のずらし(m)、z: 1 テクセルの大きさ(uv)
    shadow: [f32; 4],
}

/// 影のマップの一辺(テクセル)
const SHADOW_SIZE: u32 = 2048;

#[repr(C)]
#[derive(Clone, Copy, bytemuck::Pod, bytemuck::Zeroable)]
struct Inst {
    m: [[f32; 4]; 3],
    color: [f32; 4],
    id: u32,
    flags: u32,
    _pad: [u32; 2],
}

#[repr(C)]
#[derive(Clone, Copy, bytemuck::Pod, bytemuck::Zeroable)]
struct LineVertex {
    pos: [f32; 3],
    color: [f32; 4],
}

struct GpuMesh {
    faces: wgpu::Buffer,
    n_faces: u32,
    edges: wgpu::Buffer,
    n_edges: u32,
}

struct Targets {
    size: (u32, u32),
    color: wgpu::TextureView,
    depth: wgpu::TextureView,
    id: wgpu::Texture,
    id_depth: wgpu::TextureView,
}

/// 足りなくなったら作り直す頂点バッファ
struct Grow {
    buf: wgpu::Buffer,
}

impl Grow {
    fn new(device: &wgpu::Device) -> Grow {
        Grow {
            buf: Self::alloc(device, 1 << 16),
        }
    }

    fn alloc(device: &wgpu::Device, size: u64) -> wgpu::Buffer {
        device.create_buffer(&wgpu::BufferDescriptor {
            label: None,
            size,
            usage: wgpu::BufferUsages::VERTEX | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        })
    }

    fn write(&mut self, device: &wgpu::Device, queue: &wgpu::Queue, data: &[u8]) {
        if data.len() as u64 > self.buf.size() {
            self.buf = Self::alloc(device, (data.len() as u64).next_power_of_two());
        }
        if !data.is_empty() {
            queue.write_buffer(&self.buf, 0, data);
        }
    }
}

const MSAA: u32 = 4;
const FACE_ATTRS: [wgpu::VertexAttribute; 2] = wgpu::vertex_attr_array![0 => Float32x3, 1 => Float32x3];
const EDGE_ATTRS: [wgpu::VertexAttribute; 1] = wgpu::vertex_attr_array![0 => Float32x3];
const LINE_ATTRS: [wgpu::VertexAttribute; 2] = wgpu::vertex_attr_array![0 => Float32x3, 1 => Float32x4];
const UI_ATTRS: [wgpu::VertexAttribute; 3] = wgpu::vertex_attr_array![0 => Float32x2, 1 => Float32x2, 2 => Float32x4];
const DEPTH: wgpu::TextureFormat = wgpu::TextureFormat::Depth32Float;
const ID: wgpu::TextureFormat = wgpu::TextureFormat::R32Uint;

struct Pipelines {
    bg: wgpu::RenderPipeline,
    ground: wgpu::RenderPipeline,
    mesh: wgpu::RenderPipeline,
    xray: wgpu::RenderPipeline,
    edge: wgpu::RenderPipeline,
    edge_top: wgpu::RenderPipeline,
    line: wgpu::RenderPipeline,
    ui: wgpu::RenderPipeline,
    id: wgpu::RenderPipeline,
    /// 太陽から見た深度だけの描画(影のマップ)
    shadow: wgpu::RenderPipeline,
}

type Draw = (MeshKey, Lod, std::ops::Range<u32>);

/// 1 フレーム分の描画の準備(カリング・LOD・インスタンスの並び)
struct Prepared {
    globals: Globals,
    draws: Vec<Draw>,
    /// `draws` の先頭の、不透明な描画の数(残りは半透明の色を持つ要素。比較の旧版の表示)
    n_opaque: usize,
    /// GPU 側のカリングをするときのカメラ(`draws` は空。選択要素だけ CPU が作る)
    cull: Option<cull::Params>,
    /// 選択要素(輪郭を最前面に描く)
    selected: Vec<Draw>,
    insts: Vec<Inst>,
}

/// 属性フィルタ(カテゴリ・フロア・系統)の表。`Scene` の添字ごとに 1 回だけ `ViewState::visible_attrs` で決め、
/// 要素ごとの判定は配列の引き(`item_hidden`)だけにする
struct AttrHidden {
    cat: Vec<bool>,
    level: Vec<bool>,
    system: Vec<bool>,
}

impl AttrHidden {
    fn new(scene: &Scene, view: &ViewState) -> Self {
        AttrHidden {
            cat: scene
                .categories
                .iter()
                .map(|c| !view.visible_attrs(None, None, Some(c)))
                .collect(),
            level: scene
                .levels
                .iter()
                .map(|l| !view.visible_attrs(*l, None, None))
                .collect(),
            system: scene
                .systems
                .iter()
                .enumerate()
                .map(|(i, s)| i > 0 && !view.visible_attrs(None, Some(s), None))
                .collect(),
        }
    }

    #[inline]
    fn item_hidden(&self, it: &scene::SceneItem) -> bool {
        self.cat[it.category as usize] | self.level[it.level as usize] | self.system[it.system as usize]
    }
}

pub struct Renderer {
    pub device: wgpu::Device,
    pub queue: wgpu::Queue,
    pub format: wgpu::TextureFormat,
    p: Pipelines,
    globals: wgpu::Buffer,
    globals_bg: wgpu::BindGroup,
    /// 影のマップへ描くときの globals(view_proj = 太陽の射影)
    shadow_globals: wgpu::Buffer,
    shadow_bg: wgpu::BindGroup,
    shadow_view: wgpu::TextureView,
    ui_uniform: wgpu::Buffer,
    ui_bg: wgpu::BindGroup,
    atlas: wgpu::Texture,
    meshes: HashMap<(MeshKey, Lod), GpuMesh>,
    insts: Grow,
    cull_pipes: Option<cull::CullPipes>,
    cull: Option<cull::Cull>,
    /// 作れなかった(上限超え)シーンの `rev`。毎フレーム作り直さない
    cull_failed: u64,
    /// 要素数がこれ以上のシーンは GPU 側でカリングする(小さいシーンは CPU の経路のまま)。`usize::MAX` で無効
    pub cull_threshold: usize,
    lines: Grow,
    ui: Grow,
    targets: Option<Targets>,
    pub text: Text,
    pub stats: Stats,
}

struct P<'a> {
    label: &'a str,
    layout: &'a wgpu::PipelineLayout,
    module: &'a wgpu::ShaderModule,
    vs: &'a str,
    fs: &'a str,
    buffers: &'a [Option<wgpu::VertexBufferLayout<'a>>],
    topology: wgpu::PrimitiveTopology,
    /// (比較, 書き込み)
    depth: (wgpu::CompareFunction, bool),
    blend: bool,
    target: wgpu::TextureFormat,
    samples: u32,
}

fn pipeline(device: &wgpu::Device, p: P) -> wgpu::RenderPipeline {
    device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
        label: Some(p.label),
        layout: Some(p.layout),
        vertex: wgpu::VertexState {
            module: p.module,
            entry_point: Some(p.vs),
            compilation_options: Default::default(),
            buffers: p.buffers,
        },
        primitive: wgpu::PrimitiveState {
            topology: p.topology,
            ..Default::default()
        },
        depth_stencil: Some(wgpu::DepthStencilState {
            format: DEPTH,
            depth_write_enabled: Some(p.depth.1),
            depth_compare: Some(p.depth.0),
            stencil: Default::default(),
            bias: Default::default(),
        }),
        multisample: wgpu::MultisampleState {
            count: p.samples,
            ..Default::default()
        },
        fragment: Some(wgpu::FragmentState {
            module: p.module,
            entry_point: Some(p.fs),
            compilation_options: Default::default(),
            targets: &[Some(wgpu::ColorTargetState {
                format: p.target,
                blend: p.blend.then_some(wgpu::BlendState::ALPHA_BLENDING),
                write_mask: wgpu::ColorWrites::ALL,
            })],
        }),
        multiview_mask: None,
        cache: None,
    })
}

impl Renderer {
    pub fn new(gpu: &Gpu, format: wgpu::TextureFormat) -> Renderer {
        let device = gpu.device.clone();
        let mesh_sm = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("mesh"),
            source: wgpu::ShaderSource::Wgsl(include_str!("mesh.wgsl").into()),
        });
        let ui_sm = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("ui"),
            source: wgpu::ShaderSource::Wgsl(include_str!("ui.wgsl").into()),
        });
        let uniform = |b| wgpu::BindGroupLayoutEntry {
            binding: b,
            visibility: wgpu::ShaderStages::VERTEX_FRAGMENT,
            ty: wgpu::BindingType::Buffer {
                ty: wgpu::BufferBindingType::Uniform,
                has_dynamic_offset: false,
                min_binding_size: None,
            },
            count: None,
        };
        let g_layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: None,
            entries: &[
                uniform(0),
                wgpu::BindGroupLayoutEntry {
                    binding: 1,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Texture {
                        sample_type: wgpu::TextureSampleType::Depth,
                        view_dimension: wgpu::TextureViewDimension::D2,
                        multisampled: false,
                    },
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 2,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Comparison),
                    count: None,
                },
            ],
        });
        // 影のマップへ描く間は、そのマップを束ねられない。uniform だけの layout を別に持つ
        let shadow_layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: None,
            entries: &[uniform(0)],
        });
        let ui_layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: None,
            entries: &[
                uniform(0),
                wgpu::BindGroupLayoutEntry {
                    binding: 1,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Texture {
                        sample_type: wgpu::TextureSampleType::Float { filterable: true },
                        view_dimension: wgpu::TextureViewDimension::D2,
                        multisampled: false,
                    },
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 2,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering),
                    count: None,
                },
            ],
        });
        let uniform_buf = |label, size| {
            device.create_buffer(&wgpu::BufferDescriptor {
                label: Some(label),
                size,
                usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
                mapped_at_creation: false,
            })
        };
        let globals = uniform_buf("globals", size_of::<Globals>() as u64);
        let shadow_tex = device.create_texture(&wgpu::TextureDescriptor {
            label: Some("影"),
            size: wgpu::Extent3d {
                width: SHADOW_SIZE,
                height: SHADOW_SIZE,
                depth_or_array_layers: 1,
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: DEPTH,
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::TEXTURE_BINDING,
            view_formats: &[],
        });
        let shadow_view = shadow_tex.create_view(&Default::default());
        let shadow_samp = device.create_sampler(&wgpu::SamplerDescriptor {
            mag_filter: wgpu::FilterMode::Linear,
            min_filter: wgpu::FilterMode::Linear,
            compare: Some(wgpu::CompareFunction::LessEqual),
            ..Default::default()
        });
        let globals_bg = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: None,
            layout: &g_layout,
            entries: &[
                wgpu::BindGroupEntry {
                    binding: 0,
                    resource: globals.as_entire_binding(),
                },
                wgpu::BindGroupEntry {
                    binding: 1,
                    resource: wgpu::BindingResource::TextureView(&shadow_view),
                },
                wgpu::BindGroupEntry {
                    binding: 2,
                    resource: wgpu::BindingResource::Sampler(&shadow_samp),
                },
            ],
        });
        let shadow_globals = uniform_buf("影の globals", size_of::<Globals>() as u64);
        let shadow_bg = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: None,
            layout: &shadow_layout,
            entries: &[wgpu::BindGroupEntry {
                binding: 0,
                resource: shadow_globals.as_entire_binding(),
            }],
        });
        let ui_uniform = uniform_buf("ui", 16);
        let atlas = device.create_texture(&wgpu::TextureDescriptor {
            label: Some("文字"),
            size: wgpu::Extent3d {
                width: ui::ATLAS,
                height: ui::ATLAS,
                depth_or_array_layers: 1,
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: wgpu::TextureFormat::R8Unorm,
            usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
            view_formats: &[],
        });
        let sampler = device.create_sampler(&wgpu::SamplerDescriptor {
            mag_filter: wgpu::FilterMode::Linear,
            min_filter: wgpu::FilterMode::Linear,
            ..Default::default()
        });
        let ui_bg = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: None,
            layout: &ui_layout,
            entries: &[
                wgpu::BindGroupEntry {
                    binding: 0,
                    resource: ui_uniform.as_entire_binding(),
                },
                wgpu::BindGroupEntry {
                    binding: 1,
                    resource: wgpu::BindingResource::TextureView(&atlas.create_view(&Default::default())),
                },
                wgpu::BindGroupEntry {
                    binding: 2,
                    resource: wgpu::BindingResource::Sampler(&sampler),
                },
            ],
        });
        let layout = |l: &wgpu::BindGroupLayout| {
            device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
                label: None,
                bind_group_layouts: &[Some(l)],
                immediate_size: 0,
            })
        };
        let (g_pl, ui_pl, sh_pl) = (layout(&g_layout), layout(&ui_layout), layout(&shadow_layout));

        let inst = wgpu::VertexBufferLayout {
            array_stride: size_of::<Inst>() as u64,
            step_mode: wgpu::VertexStepMode::Instance,
            attributes: &wgpu::vertex_attr_array![2 => Float32x4, 3 => Float32x4, 4 => Float32x4, 5 => Float32x4, 6 => Uint32, 7 => Uint32],
        };
        let vertex = |stride, attributes| wgpu::VertexBufferLayout {
            array_stride: stride,
            step_mode: wgpu::VertexStepMode::Vertex,
            attributes,
        };
        let faces = [Some(vertex(24, &FACE_ATTRS)), Some(inst.clone())];
        let edges = [Some(vertex(12, &EDGE_ATTRS)), Some(inst)];
        let lines = [Some(vertex(size_of::<LineVertex>() as u64, &LINE_ATTRS))];
        let uis = [Some(vertex(size_of::<UiVertex>() as u64, &UI_ATTRS))];

        use wgpu::CompareFunction::{Always, Less, LessEqual};
        use wgpu::PrimitiveTopology::{LineList, TriangleList};
        let base = |label, vs, fs, buffers, topology, depth, blend| P {
            label,
            layout: &g_pl,
            module: &mesh_sm,
            vs,
            fs,
            buffers,
            topology,
            depth,
            blend,
            target: format,
            samples: MSAA,
        };
        let mk = |p| pipeline(&device, p);
        let p = Pipelines {
            bg: mk(base(
                "背景",
                "vs_bg",
                "fs_bg",
                &[],
                TriangleList,
                (Always, false),
                false,
            )),
            ground: mk(base(
                "地面",
                "vs_ground",
                "fs_ground",
                &[],
                TriangleList,
                (Less, true),
                true,
            )),
            mesh: mk(base(
                "面",
                "vs_mesh",
                "fs_mesh",
                &faces,
                TriangleList,
                (Less, true),
                false,
            )),
            xray: mk(base(
                "半透明",
                "vs_mesh",
                "fs_mesh",
                &faces,
                TriangleList,
                (Less, false),
                true,
            )),
            edge: mk(base(
                "輪郭",
                "vs_edge",
                "fs_flat",
                &edges,
                LineList,
                (LessEqual, false),
                true,
            )),
            edge_top: mk(base(
                "選択の輪郭",
                "vs_edge",
                "fs_flat",
                &edges,
                LineList,
                (Always, false),
                true,
            )),
            line: mk(base(
                "線",
                "vs_line",
                "fs_line",
                &lines,
                LineList,
                (LessEqual, false),
                true,
            )),
            ui: mk(P {
                label: "2D",
                layout: &ui_pl,
                module: &ui_sm,
                vs: "vs",
                fs: "fs",
                buffers: &uis,
                topology: TriangleList,
                depth: (Always, false),
                blend: true,
                target: format,
                samples: MSAA,
            }),
            id: mk(P {
                target: ID,
                samples: 1,
                ..base("ID", "vs_mesh", "fs_id", &faces, TriangleList, (Less, true), false)
            }),
            shadow: device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
                label: Some("影"),
                layout: Some(&sh_pl),
                vertex: wgpu::VertexState {
                    module: &mesh_sm,
                    entry_point: Some("vs_mesh"),
                    compilation_options: Default::default(),
                    buffers: &faces,
                },
                primitive: wgpu::PrimitiveState::default(),
                depth_stencil: Some(wgpu::DepthStencilState {
                    format: DEPTH,
                    depth_write_enabled: Some(true),
                    depth_compare: Some(Less),
                    stencil: Default::default(),
                    bias: wgpu::DepthBiasState {
                        constant: 2,
                        slope_scale: 2.0,
                        clamp: 0.0,
                    },
                }),
                multisample: Default::default(),
                fragment: None,
                multiview_mask: None,
                cache: None,
            }),
        };
        let cull_pipes = device
            .features()
            .contains(wgpu::Features::INDIRECT_FIRST_INSTANCE)
            .then(|| cull::CullPipes::new(&device));
        Renderer {
            cull_pipes,
            cull: None,
            cull_failed: u64::MAX,
            cull_threshold: 20_000,
            insts: Grow::new(&device),
            lines: Grow::new(&device),
            ui: Grow::new(&device),
            device,
            queue: gpu.queue.clone(),
            format,
            p,
            globals,
            globals_bg,
            shadow_globals,
            shadow_bg,
            shadow_view,
            ui_uniform,
            ui_bg,
            atlas,
            meshes: HashMap::new(),
            targets: None,
            text: Text::new(),
            stats: Stats::default(),
        }
    }

    /// オフスクリーンの描画先(PNG に読み出せる)
    pub fn offscreen(&self, w: u32, h: u32) -> wgpu::Texture {
        self.device.create_texture(&wgpu::TextureDescriptor {
            label: Some("オフスクリーン"),
            size: wgpu::Extent3d {
                width: w,
                height: h,
                depth_or_array_layers: 1,
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: self.format,
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT
                | wgpu::TextureUsages::COPY_SRC
                | wgpu::TextureUsages::TEXTURE_BINDING,
            view_formats: &[],
        })
    }

    fn targets(&mut self, size: (u32, u32)) {
        if self.targets.as_ref().is_some_and(|t| t.size == size) {
            return;
        }
        let tex = |label, format, samples, usage| {
            self.device.create_texture(&wgpu::TextureDescriptor {
                label: Some(label),
                size: wgpu::Extent3d {
                    width: size.0,
                    height: size.1,
                    depth_or_array_layers: 1,
                },
                mip_level_count: 1,
                sample_count: samples,
                dimension: wgpu::TextureDimension::D2,
                format,
                usage,
                view_formats: &[],
            })
        };
        let ra = wgpu::TextureUsages::RENDER_ATTACHMENT;
        let view = |t: wgpu::Texture| t.create_view(&Default::default());
        self.targets = Some(Targets {
            size,
            color: view(tex("MSAA", self.format, MSAA, ra)),
            depth: view(tex("深度", DEPTH, MSAA, ra)),
            id: tex("ID", ID, 1, ra | wgpu::TextureUsages::COPY_SRC),
            id_depth: view(tex("ID の深度", DEPTH, 1, ra)),
        });
    }

    fn upload(&mut self, library: &MeshLibrary, key: MeshKey, lod: Lod) {
        if self.meshes.contains_key(&(key, lod)) {
            return;
        }
        let Some(m) = library.lod(key, lod) else { return };
        let (faces, edges) = gpu_geometry(&m);
        let buf = |label, data: &[u8]| {
            self.device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
                label: Some(label),
                contents: data,
                usage: wgpu::BufferUsages::VERTEX,
            })
        };
        let g = GpuMesh {
            faces: buf("面", bytemuck::cast_slice(&faces)),
            n_faces: faces.len() as u32,
            edges: buf("輪郭", bytemuck::cast_slice(&edges)),
            n_edges: edges.len() as u32,
        };
        self.meshes.insert((key, lod), g);
    }

    /// 今のシーンで使わないメッシュを GPU から捨てる(ドキュメントが変わったとき)
    pub fn retain(&mut self, scene: &Scene) {
        let keep: std::collections::HashSet<MeshKey> = scene.meshes.iter().copied().collect();
        self.meshes.retain(|(k, _), _| keep.contains(k));
    }

    /// このシーンを GPU 側でカリングするか。常駐データがなければ作る
    fn use_cull(&mut self, f: &Frame) -> bool {
        let scene = f.scene;
        if self.cull_pipes.is_none() || scene.len() < self.cull_threshold {
            return false;
        }
        if self.cull.as_ref().is_none_or(|c| c.rev != scene.rev) {
            self.cull = None;
            if self.cull_failed == scene.rev {
                return false;
            }
            let pipes = self.cull_pipes.as_ref().expect("あるはず");
            self.cull = cull::Cull::build(&self.device, pipes, scene, f.library);
            if self.cull.is_none() {
                self.cull_failed = scene.rev;
            }
        }
        self.cull.is_some()
    }

    /// 画面上の大きさ(px) = 大きさ * k / 視点からの距離。遠近でも平行投影でも同じ式になる
    fn px_scale(view: &ViewState, vp: Rect) -> f64 {
        vp.h as f64 / (2.0 * (view.camera.fov_y / 2.0).tan())
    }

    /// GPU 側でカリングする経路。要素に比例する CPU の仕事はなく、表示フィルタ・選択が変わったときだけ `vis` を作り直す
    fn prepare_gpu(&mut self, f: &Frame, vp: Rect) -> Prepared {
        let (scene, view) = (f.scene, f.view);
        let vpm = view.camera.view_proj(vp.w as f64 / vp.h as f64);
        let r = [0, 1, 2, 3].map(|i| vpm.row(i));
        let planes = [r[3] + r[0], r[3] - r[0], r[3] + r[1], r[3] - r[1], r[2], r[3] - r[2]]
            .map(|p| [p.x as f32, p.y as f32, p.z as f32, p.w as f32]);
        let v4 = |a: [f64; 3], w: f32| [a[0] as f32, a[1] as f32, a[2] as f32, w];
        let clip = view.section.map(|s| (s.min, s.max));
        let k = Self::px_scale(view, vp);
        let c = self.cull.as_mut().expect("use_cull で作った");
        c.update_vis(&self.queue, scene, view);
        let params = cull::Params {
            planes,
            eye: v4(view.camera.eye(), 1.0),
            clip_min: clip.map_or([0.0; 4], |c| v4(c.0, 1.0)),
            clip_max: clip.map_or([0.0; 4], |c| v4(c.1, 1.0)),
            sel: linear(daidalos_view::rgb(daidalos_view::SELECTED)),
            n: c.n,
            ns: c.ns,
            k: k as f32,
            min_px: cull::MIN_PX,
        };
        // 選択要素は、輪郭を最前面に描くために CPU でも作る(数は選択の数だけ)
        let frustum = Frustum::new(&vpm);
        let eye = DVec3::from(view.camera.eye());
        let attr = AttrHidden::new(scene, view);
        let filter_ids = !view.hidden.is_empty() || view.isolated.is_some() || !view.filter_hidden.is_empty();
        let sel_color = linear(daidalos_view::rgb(daidalos_view::SELECTED));
        let mut insts = Vec::new();
        let mut sel: Vec<(u32, Lod, Inst)> = Vec::new();
        for id in &view.selection {
            let Ok(i) = scene.items.binary_search_by_key(id, |it| it.id) else {
                continue;
            };
            let it = &scene.items[i];
            if attr.item_hidden(it)
                || (filter_ids && !view.visible(it.id, None))
                || view.clipped(&it.bounds)
                || !frustum.intersects(&it.bounds)
            {
                continue;
            }
            let size = DVec3::from(it.bounds.max).distance(DVec3::from(it.bounds.min));
            let boxed = Lod::for_view(size, DVec3::from(it.bounds.center()).distance(eye)) == Lod::Box;
            let inst = Inst {
                m: it.transform,
                color: sel_color,
                id: i as u32 + 1,
                flags: 1,
                _pad: [0; 2],
            };
            sel.push((it.slot, if boxed { Lod::Box } else { Lod::Detail }, inst));
        }
        sel.sort_by_key(|s| (s.0, s.1 == Lod::Box));
        let mut selected = Vec::new();
        for (slot, lod, inst) in sel {
            let k = insts.len() as u32;
            insts.push(inst);
            selected.push((scene.meshes[slot as usize], lod, k..k + 1));
        }
        Prepared {
            globals: Self::globals(scene, view, &vpm),
            draws: Vec::new(),
            n_opaque: 0,
            cull: Some(params),
            selected,
            insts,
        }
    }

    /// カリング・LOD・選択の振り分けをして、メッシュごとにまとめたインスタンスを作る
    fn prepare(&mut self, f: &Frame, vp: Rect) -> Prepared {
        if self.use_cull(f) {
            return self.prepare_gpu(f, vp);
        }
        let (scene, view) = (f.scene, f.view);
        let cam = &view.camera;
        let vpm = cam.view_proj(vp.w as f64 / vp.h as f64);
        let frustum = Frustum::new(&vpm);
        let eye = DVec3::from(cam.eye());
        let attr = AttrHidden::new(scene, view);
        let filter_ids = !view.hidden.is_empty() || view.isolated.is_some() || !view.filter_hidden.is_empty();
        let px = Self::px_scale(view, vp);
        let mut stats = Stats::default();
        // バケット = スロット × 2(詳細 / 箱)
        let nb = scene.meshes.len() * 2;
        let mut counts = vec![0u32; nb * 2];
        let mut picked: Vec<(u32, usize, bool)> = Vec::with_capacity(scene.items.len());
        for (i, it) in scene.items.iter().enumerate() {
            if attr.item_hidden(it)
                || (filter_ids && !view.visible(it.id, None))
                || view.clipped(&it.bounds)
                || !frustum.intersects(&it.bounds)
            {
                stats.culled += 1;
                continue;
            }
            let c = DVec3::from(it.bounds.center());
            let size = DVec3::from(it.bounds.max).distance(DVec3::from(it.bounds.min));
            let sel = !view.selection.is_empty() && view.is_selected(it.id);
            // 小さすぎる要素は描かない(選択中は除く)
            if !sel && size * px < cull::MIN_PX as f64 * c.distance(eye) {
                stats.culled += 1;
                continue;
            }
            let boxed = Lod::for_view(size, c.distance(eye)) == Lod::Box;
            // 色の不透明度が 1 未満の要素は、不透明な要素を描いた後に別のバケットで描く
            let translucent = !sel && it.tint.is_some_and(|t| t[3] < 0.99);
            let b = it.slot * 2 + boxed as u32 + if translucent { nb as u32 } else { 0 };
            stats.boxed += boxed as usize;
            counts[b as usize] += 1;
            picked.push((b, i, sel));
        }
        let mut start = vec![0u32; nb * 2 + 1];
        for b in 0..nb * 2 {
            start[b + 1] = start[b] + counts[b];
        }
        let n = picked.len();
        let mut insts = vec![Inst::zeroed(); n];
        let mut fill = start.clone();
        let sel_color = linear(daidalos_view::rgb(daidalos_view::SELECTED));
        let mut sel_insts = Vec::new();
        for &(b, i, sel) in &picked {
            let it = &scene.items[i];
            let inst = Inst {
                m: it.transform,
                color: if sel {
                    sel_color
                } else {
                    it.tint.map_or_else(|| linear(scene.base_color(it)), linear)
                },
                id: i as u32 + 1,
                flags: sel as u32,
                _pad: [0; 2],
            };
            insts[fill[b as usize] as usize] = inst;
            fill[b as usize] += 1;
            if sel {
                sel_insts.push((b, inst));
            }
        }
        let lod_of = |b: usize| if b % 2 == 1 { Lod::Box } else { Lod::Detail };
        let draws: Vec<Draw> = (0..nb * 2)
            .filter(|&b| counts[b] > 0)
            .map(|b| (scene.meshes[(b % nb) / 2], lod_of(b % nb), start[b]..start[b + 1]))
            .collect();
        let n_opaque = (0..nb).filter(|&b| counts[b] > 0).count();
        sel_insts.sort_by_key(|s| s.0);
        let mut selected = Vec::new();
        for (b, inst) in sel_insts {
            let k = insts.len() as u32;
            insts.push(inst);
            selected.push((scene.meshes[(b as usize % nb) / 2], lod_of(b as usize % nb), k..k + 1));
        }
        stats.drawn = n;
        self.stats = stats;

        let globals = Self::globals(scene, view, &vpm);
        Prepared {
            globals,
            draws,
            n_opaque,
            cull: None,
            selected,
            insts,
        }
    }

    fn globals(scene: &Scene, view: &ViewState, vpm: &glam::DMat4) -> Globals {
        let cam = &view.camera;
        let style = view.style;
        let face = match style {
            Style::HiddenLine => 1.0,
            Style::XRay => 2.0,
            _ => 0.0,
        };
        let edge = match style {
            Style::Wireframe => [0.10, 0.12, 0.15, 1.0],
            Style::XRay => [0.05, 0.07, 0.10, 0.35],
            _ => [0.02, 0.025, 0.03, 0.9],
        };
        let b = scene.bounds;
        let (gc, gr) = if b.is_empty() {
            ([0.0; 3], 100.0)
        } else {
            let r = (b.max[0] - b.min[0]).hypot(b.max[1] - b.min[1]).max(20.0);
            (b.center(), r * 1.6)
        };
        let clip = view.section.map(|s| (s.min, s.max));
        let v4 = |a: [f64; 3], w: f32| [a[0] as f32, a[1] as f32, a[2] as f32, w];
        // 太陽が地平の上にあり、影をつける設定のときだけ、太陽から見た平行投影を作る
        let r = if b.is_empty() {
            50.0
        } else {
            0.75 * DVec3::from(b.max).distance(DVec3::from(b.min)).max(10.0)
        };
        let light = view
            .sun
            .as_ref()
            .filter(|s| s.shadow && s.dir[2] > 0.02 && !b.is_empty() && !matches!(style, Style::Wireframe))
            .map(|s| {
                let (c, d) = (DVec3::from(b.center()), DVec3::from(s.dir).normalize());
                let up = if d.z.abs() > 0.99 { DVec3::Y } else { DVec3::Z };
                glam::dcamera::rh::proj::directx::orthographic(-r, r, -r, r, 0.1, 4.0 * r)
                    * glam::dcamera::rh::view::look_at_mat4(c + d * 2.0 * r, c, up)
            });
        Globals {
            view_proj: vpm.as_mat4().to_cols_array_2d(),
            eye: v4(cam.eye(), 1.0),
            clip_min: clip.map_or([0.0; 4], |c| v4(c.0, 1.0)),
            clip_max: clip.map_or([0.0; 4], |c| v4(c.1, 1.0)),
            face: [face, 0.22, 0.0015, 0.0],
            edge: linear(edge),
            selected: linear(daidalos_view::rgb(0xd9480f)),
            ground: [gc[0] as f32, gc[1] as f32, b.min[2].min(0.0) as f32 - 0.02, gr as f32],
            sun: view.sun.as_ref().map_or([0.0; 4], |s| v4(s.dir, 1.0)),
            light_vp: light.map_or([[0.0; 4]; 4], |m| m.as_mat4().to_cols_array_2d()),
            shadow: [
                f32::from(light.is_some()),
                (2.0 * r / SHADOW_SIZE as f64 * 1.5) as f32,
                1.0 / SHADOW_SIZE as f32,
                0.0,
            ],
        }
    }

    /// 通り芯(赤い破線)と断面ボックスの枠
    fn lines3d(&self, f: &Frame) -> Vec<LineVertex> {
        let mut out = Vec::new();
        let red = linear([0.82, 0.38, 0.38, 0.9]);
        let z = f.scene.bounds.min[2].min(0.0) as f32 + 0.01;
        for (id, g) in &f.scene.grids {
            if !f.view.visible(*id, Some("通り芯")) {
                continue;
            }
            let (a, b) = (g.start.map(|v| v as f32), g.end.map(|v| v as f32));
            let len = ((b[0] - a[0]).powi(2) + (b[1] - a[1]).powi(2)).sqrt();
            let mut t = 0.0;
            while t < len {
                for u in [t, (t + 1.2).min(len)] {
                    out.push(LineVertex {
                        pos: [a[0] + (b[0] - a[0]) * u / len, a[1] + (b[1] - a[1]) * u / len, z],
                        color: red,
                    });
                }
                t += 1.8;
            }
        }
        if let Some(sun) = &f.view.sun {
            Self::sun_lines(f, sun, &mut out);
        }
        for (a, b, c) in f.view.lines3d.iter().chain(&f.view.cad3d) {
            for p in [a, b] {
                out.push(LineVertex {
                    pos: p.map(|v| v as f32),
                    color: linear(*c),
                });
            }
        }
        // 保守エリア: 外周と斜めのハッチで、床に半透明の領域を置いたように見せる
        let zc = linear([0.96, 0.62, 0.20, 0.8]);
        for ring in &f.scene.zones {
            let n = ring.len();
            let (mut lo, mut hi) = (f64::INFINITY, f64::NEG_INFINITY);
            for i in 0..n {
                let (a, b) = (ring[i], ring[(i + 1) % n]);
                for p in [a, b] {
                    out.push(LineVertex {
                        pos: [p[0] as f32, p[1] as f32, z],
                        color: zc,
                    });
                }
                lo = lo.min(a[0] - a[1]);
                hi = hi.max(a[0] - a[1]);
            }
            // x - y = c の線で切る(凸多角形なので交点は 2 つ)
            let mut c = lo + 0.4;
            while c < hi {
                let mut pts = Vec::new();
                for i in 0..n {
                    let (a, b) = (ring[i], ring[(i + 1) % n]);
                    let (fa, fb) = (a[0] - a[1] - c, b[0] - b[1] - c);
                    if (fa > 0.0) != (fb > 0.0) {
                        let t = fa / (fa - fb);
                        pts.push([a[0] + (b[0] - a[0]) * t, a[1] + (b[1] - a[1]) * t]);
                    }
                }
                if let [p, q] = pts[..] {
                    for p in [p, q] {
                        out.push(LineVertex {
                            pos: [p[0] as f32, p[1] as f32, z],
                            color: zc,
                        });
                    }
                }
                c += 0.5;
            }
        }
        if let Some(s) = f.view.section {
            let c = linear([0.85, 0.28, 0.06, 1.0]);
            let p = daidalos_geom::Mesh::cuboid(&s).positions;
            for (i, j) in [
                (0, 1),
                (2, 3),
                (4, 5),
                (6, 7),
                (0, 2),
                (1, 3),
                (4, 6),
                (5, 7),
                (0, 4),
                (1, 5),
                (2, 6),
                (3, 7),
            ] {
                for k in [i, j] {
                    out.push(LineVertex {
                        pos: p[k].map(|v| v as f32),
                        color: c,
                    });
                }
            }
        }
        out
    }

    /// 日照: 建物の外形(AABB)が地面に落とす影の輪郭と、サンパス(軌跡と今の太陽)
    fn sun_lines(f: &Frame, sun: &daidalos_view::SunView, out: &mut Vec<LineVertex>) {
        let b = f.scene.bounds;
        if b.is_empty() {
            return;
        }
        let c = b.center();
        let r = (b.max[0] - b.min[0]).hypot(b.max[1] - b.min[1]).max(20.0);
        let z0 = b.min[2].min(0.0);
        let mut seg = |p: [f64; 3], q: [f64; 3], col: [f32; 4]| {
            for a in [p, q] {
                out.push(LineVertex {
                    pos: a.map(|v| v as f32),
                    color: col,
                });
            }
        };
        let d = sun.dir;
        if d[2] > 0.02 {
            // 8 隅を地面へ落とし、凸包の外周を線で結ぶ
            let pts: Vec<[f64; 2]> = (0..8)
                .map(|i| {
                    let p = [
                        if i & 1 == 0 { b.min[0] } else { b.max[0] },
                        if i & 2 == 0 { b.min[1] } else { b.max[1] },
                        if i & 4 == 0 { b.min[2] } else { b.max[2] },
                    ];
                    let t = (p[2] - z0) / d[2];
                    [p[0] - d[0] * t, p[1] - d[1] * t]
                })
                .collect();
            let hull = convex_hull(pts);
            let col = linear([0.12, 0.14, 0.2, 0.9]);
            for i in 0..hull.len() {
                let (p, q) = (hull[i], hull[(i + 1) % hull.len()]);
                seg([p[0], p[1], z0 + 0.03], [q[0], q[1], z0 + 0.03], col);
            }
        }
        if sun.show_path {
            let col = linear([0.95, 0.65, 0.1, 1.0]);
            for path in &sun.paths {
                for w in path.windows(2) {
                    let pt = |d: [f64; 3]| [c[0] + d[0] * r, c[1] + d[1] * r, z0 + d[2] * r];
                    seg(pt(w[0]), pt(w[1]), col);
                }
            }
            if d[2] > 0.0 {
                let p = [c[0] + d[0] * r, c[1] + d[1] * r, z0 + d[2] * r];
                let k = r * 0.03;
                for (a, b2) in [
                    ([k, 0.0, 0.0], [-k, 0.0, 0.0]),
                    ([0.0, k, 0.0], [0.0, -k, 0.0]),
                    ([0.0, 0.0, k], [0.0, 0.0, -k]),
                ] {
                    seg(
                        [p[0] + a[0], p[1] + a[1], p[2] + a[2]],
                        [p[0] + b2[0], p[1] + b2[1], p[2] + b2[2]],
                        col,
                    );
                }
                seg([c[0], c[1], z0], p, linear([0.95, 0.65, 0.1, 0.35]));
            }
        }
    }

    fn ui_vertices(&mut self, f: &Frame, size: (u32, u32)) -> Vec<UiVertex> {
        let mut out = Vec::new();
        let sel = |id: ElementId| f.view.is_selected(id);
        for s in [&f.sheet, &f.sheet2].into_iter().flatten() {
            let r = s.rect;
            ui::rect(&mut out, [r.x, r.y], [r.x + r.w, r.y + r.h], s.palette.paper);
            let mut v = Vec::new();
            ui::tessellate(s.drawing, &s.xform, &sel, &s.palette, &mut self.text, &mut v);
            // 図面の範囲の外は三角形ごと捨てる(境目の欠けは目立たない)
            v.chunks(3)
                .filter(|t| t.iter().all(|p| r.contains([p.pos[0] as f64, p.pos[1] as f64])))
                .for_each(|t| out.extend_from_slice(t));
            if let Some(v3) = f.view3d {
                let y = r.y.min(v3.y + v3.h);
                ui::rect(
                    &mut out,
                    [0.0, y - 1.5],
                    [size.0 as f32, y + 1.5],
                    [0.55, 0.6, 0.66, 1.0],
                );
            }
        }
        if let Some(vp) = f.view3d.filter(|_| !f.view.text3d.is_empty()) {
            let cam = &f.view.camera;
            let ppm = Self::px_scale(f.view, vp) / cam.distance.max(1e-6);
            let (vx, vy, vw, vh) = (vp.x as f64, vp.y as f64, vp.w as f64, vp.h as f64);
            let project = |p: [f64; 3]| cam.project(p, vw, vh).map(|q| [(q[0] + vx) as f32, (q[1] + vy) as f32]);
            let mut v = Vec::new();
            for t in &f.view.text3d {
                // 画面での文字の大きさ(px)。小さすぎる文字は描かない
                let px = (t.size * ppm) as f32;
                if px >= 4.0 {
                    ui::text3d(t, px.min(96.0), &project, &mut self.text, &mut v);
                }
            }
            // 3D の範囲の外は三角形ごと捨てる
            v.chunks(3)
                .filter(|t| t.iter().all(|p| vp.contains([p.pos[0] as f64, p.pos[1] as f64])))
                .for_each(|t| out.extend_from_slice(t));
        }
        if let Some(o) = f.overlay {
            ui::tessellate(
                o,
                &Xform2::PIXELS,
                &|_| false,
                &Default::default(),
                &mut self.text,
                &mut out,
            );
        }
        out
    }

    /// 1 フレーム描いて送る
    pub fn render(&mut self, target: &wgpu::TextureView, size: (u32, u32), f: &Frame) {
        self.targets(size);
        let t0 = std::time::Instant::now();
        let prep = f.view3d.map(|vp| (vp, self.prepare(f, vp)));
        let prepare_ms = t0.elapsed().as_secs_f64() * 1e3;
        let t0 = std::time::Instant::now();
        if let Some((_, p)) = &prep {
            for (k, lod, _) in p.draws.iter().chain(&p.selected) {
                self.upload(f.library, *k, *lod);
            }
            self.queue
                .write_buffer(&self.globals, 0, bytemuck::bytes_of(&p.globals));
            self.insts
                .write(&self.device, &self.queue, bytemuck::cast_slice(&p.insts));
        }
        let lines = if f.view3d.is_some() {
            self.lines3d(f)
        } else {
            Vec::new()
        };
        self.lines
            .write(&self.device, &self.queue, bytemuck::cast_slice(&lines));
        let uiv = self.ui_vertices(f, size);
        self.ui.write(&self.device, &self.queue, bytemuck::cast_slice(&uiv));
        self.queue.write_buffer(
            &self.ui_uniform,
            0,
            bytemuck::cast_slice(&[size.0 as f32, size.1 as f32, 0.0, 0.0]),
        );
        if self.text.dirty {
            self.text.dirty = false;
            self.queue.write_texture(
                self.atlas.as_image_copy(),
                &self.text.atlas,
                wgpu::TexelCopyBufferLayout {
                    offset: 0,
                    bytes_per_row: Some(ui::ATLAS),
                    rows_per_image: None,
                },
                self.atlas.size(),
            );
        }

        let upload_ms = t0.elapsed().as_secs_f64() * 1e3;
        let t0 = std::time::Instant::now();
        let mut enc = self.device.create_command_encoder(&Default::default());
        let gpu_cull = prep.as_ref().and_then(|(_, p)| p.cull);
        if let (Some(params), Some(c), Some(pipes)) = (&gpu_cull, self.cull.as_mut(), &self.cull_pipes) {
            c.encode(&self.queue, &mut enc, pipes, params);
            self.stats = Stats::default();
        }
        // 影のマップ(CPU でカリングする経路だけ。GPU カリングの大きいシーンは影なし)
        // ponytail: 画面外の要素は影を落とさない・GPU カリング時は影なし。要れば全要素を別に集める
        if let Some((_, p)) = prep
            .as_ref()
            .filter(|(_, p)| p.globals.shadow[0] > 0.5 && p.cull.is_none())
        {
            let mut sg = p.globals;
            sg.view_proj = sg.light_vp;
            self.queue
                .write_buffer(&self.shadow_globals, 0, bytemuck::bytes_of(&sg));
            let mut pass = enc.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("影"),
                color_attachments: &[],
                depth_stencil_attachment: Some(wgpu::RenderPassDepthStencilAttachment {
                    view: &self.shadow_view,
                    depth_ops: Some(wgpu::Operations {
                        load: wgpu::LoadOp::Clear(1.0),
                        store: wgpu::StoreOp::Store,
                    }),
                    stencil_ops: None,
                }),
                timestamp_writes: None,
                occlusion_query_set: None,
                multiview_mask: None,
            });
            pass.set_pipeline(&self.p.shadow);
            pass.set_bind_group(0, &self.shadow_bg, &[]);
            pass.set_vertex_buffer(1, self.insts.buf.slice(..));
            for (k, lod, r) in &p.draws {
                let Some(m) = self.meshes.get(&(*k, *lod)) else {
                    continue;
                };
                pass.set_vertex_buffer(0, m.faces.slice(..));
                pass.draw(0..m.n_faces, r.clone());
            }
        }
        {
            let t = self.targets.as_ref().expect("作った");
            let mut pass = enc.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("描画"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: &t.color,
                    depth_slice: None,
                    resolve_target: Some(target),
                    ops: wgpu::Operations {
                        load: wgpu::LoadOp::Clear(wgpu::Color::WHITE),
                        store: wgpu::StoreOp::Discard,
                    },
                })],
                depth_stencil_attachment: Some(wgpu::RenderPassDepthStencilAttachment {
                    view: &t.depth,
                    depth_ops: Some(wgpu::Operations {
                        load: wgpu::LoadOp::Clear(1.0),
                        store: wgpu::StoreOp::Discard,
                    }),
                    stencil_ops: None,
                }),
                timestamp_writes: None,
                occlusion_query_set: None,
                multiview_mask: None,
            });
            let mut calls = 0;
            let mut tris = 0;
            if let Some((vp, p)) = &prep {
                pass.set_viewport(vp.x, vp.y, vp.w, vp.h, 0.0, 1.0);
                pass.set_bind_group(0, &self.globals_bg, &[]);
                pass.set_pipeline(&self.p.bg);
                pass.draw(0..3, 0..1);
                pass.set_vertex_buffer(1, self.insts.buf.slice(..));
                let style = f.view.style;
                if style != Style::Wireframe {
                    pass.set_pipeline(if style == Style::XRay {
                        &self.p.xray
                    } else {
                        &self.p.mesh
                    });
                    if gpu_cull.is_some() {
                        calls += self.draw_cull(&mut pass, false);
                    }
                    // 半透明の色の要素は地面より後に描く(地面が上から被さって見えなくなるのを避ける)
                    let split = if style == Style::XRay {
                        p.draws.len()
                    } else {
                        p.n_opaque
                    };
                    for (k, lod, r) in &p.draws[..split] {
                        let Some(m) = self.meshes.get(&(*k, *lod)) else {
                            continue;
                        };
                        pass.set_vertex_buffer(0, m.faces.slice(..));
                        pass.draw(0..m.n_faces, r.clone());
                        calls += 1;
                        tris += (m.n_faces / 3) as usize * r.len();
                    }
                }
                // 地面は面の後に描き、縁の半透明が要素に重ならないようにする
                pass.set_pipeline(&self.p.ground);
                pass.draw(0..6, 0..1);
                if style != Style::Wireframe && style != Style::XRay && p.n_opaque < p.draws.len() {
                    pass.set_pipeline(&self.p.xray);
                    for (k, lod, r) in &p.draws[p.n_opaque..] {
                        let Some(m) = self.meshes.get(&(*k, *lod)) else {
                            continue;
                        };
                        pass.set_vertex_buffer(0, m.faces.slice(..));
                        pass.draw(0..m.n_faces, r.clone());
                        calls += 1;
                        tris += (m.n_faces / 3) as usize * r.len();
                    }
                }
                if style != Style::Shaded {
                    pass.set_pipeline(&self.p.edge);
                    if gpu_cull.is_some() {
                        calls += self.draw_cull(&mut pass, true);
                    }
                    for (k, lod, r) in &p.draws {
                        let Some(m) = self.meshes.get(&(*k, *lod)) else {
                            continue;
                        };
                        pass.set_vertex_buffer(0, m.edges.slice(..));
                        pass.draw(0..m.n_edges, r.clone());
                        calls += 1;
                    }
                }
                if !lines.is_empty() {
                    pass.set_pipeline(&self.p.line);
                    pass.set_vertex_buffer(0, self.lines.buf.slice(..));
                    pass.draw(0..lines.len() as u32, 0..1);
                }
                pass.set_pipeline(&self.p.edge_top);
                pass.set_vertex_buffer(1, self.insts.buf.slice(..));
                for (k, lod, r) in &p.selected {
                    let Some(m) = self.meshes.get(&(*k, *lod)) else {
                        continue;
                    };
                    pass.set_vertex_buffer(0, m.edges.slice(..));
                    pass.draw(0..m.n_edges, r.clone());
                    calls += 1;
                }
                pass.set_viewport(0.0, 0.0, size.0 as f32, size.1 as f32, 0.0, 1.0);
            }
            if !uiv.is_empty() {
                pass.set_pipeline(&self.p.ui);
                pass.set_bind_group(0, &self.ui_bg, &[]);
                pass.set_vertex_buffer(0, self.ui.buf.slice(..));
                pass.draw(0..uiv.len() as u32, 0..1);
                calls += 1;
            }
            self.stats.draw_calls = calls;
            if gpu_cull.is_none() {
                self.stats.triangles = tris;
            }
        }
        self.queue.submit([enc.finish()]);
        self.stats.prepare_ms = prepare_ms;
        self.stats.upload_ms = upload_ms;
        self.stats.encode_ms = t0.elapsed().as_secs_f64() * 1e3;
    }

    /// 直前の描画で GPU 側のカリングを使ったか(使えない GPU・小さいシーンでは `false`)
    pub fn culling(&self) -> bool {
        self.cull.is_some() && self.cull_threshold <= self.cull.as_ref().map_or(0, |c| c.n as usize)
    }

    /// GPU 側のカリングの間接描画(詳細はスロットごとに 1 回にまとめ、箱は 1 回)。呼んだ回数を返す
    fn draw_cull(&self, pass: &mut wgpu::RenderPass<'_>, edges: bool) -> usize {
        let Some(c) = &self.cull else { return 0 };
        let (verts, base) = if edges {
            (&c.arena_edges, (c.ns as u64 + 1) * 16)
        } else {
            (&c.arena_faces, 0)
        };
        pass.set_vertex_buffer(0, verts.slice(..));
        pass.set_vertex_buffer(1, c.detail.slice(..));
        pass.multi_draw_indirect(&c.args, base, c.ns);
        pass.set_vertex_buffer(1, c.boxes.slice(..));
        pass.draw_indirect(&c.args, base + c.ns as u64 * 16);
        2
    }

    /// GPU の処理が終わるまで待つ(計測用)。GPU 側でカリングしたときは描いた数もここで読む
    pub fn wait(&mut self) {
        let t = std::time::Instant::now();
        let _ = self.device.poll(wgpu::PollType::wait_indefinitely());
        if let Some(c) = self.cull.as_mut()
            && let Some(s) = c.read_stats(&self.device)
        {
            self.stats.drawn = s.drawn as usize;
            self.stats.boxed = s.boxed as usize;
            self.stats.culled = c.n as usize - s.drawn as usize;
            self.stats.triangles = s.triangles as usize;
        }
        self.stats.gpu_ms = t.elapsed().as_secs_f64() * 1e3;
    }

    /// ID バッファ(要素の添字 + 1、何もなければ 0)を描いて読み出す
    pub fn id_buffer(&mut self, f: &Frame, size: (u32, u32)) -> Vec<u32> {
        self.targets(size);
        let Some(vp) = f.view3d else {
            return vec![0; (size.0 * size.1) as usize];
        };
        let p = self.prepare(f, vp);
        for (k, lod, _) in &p.draws {
            self.upload(f.library, *k, *lod);
        }
        self.queue
            .write_buffer(&self.globals, 0, bytemuck::bytes_of(&p.globals));
        self.insts
            .write(&self.device, &self.queue, bytemuck::cast_slice(&p.insts));
        let mut enc = self.device.create_command_encoder(&Default::default());
        if let (Some(params), Some(c), Some(pipes)) = (&p.cull, self.cull.as_mut(), &self.cull_pipes) {
            c.encode(&self.queue, &mut enc, pipes, params);
        }
        let t = self.targets.as_ref().expect("作った");
        {
            let id_view = t.id.create_view(&Default::default());
            let mut pass = enc.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("ID"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: &id_view,
                    depth_slice: None,
                    resolve_target: None,
                    ops: wgpu::Operations {
                        load: wgpu::LoadOp::Clear(wgpu::Color::TRANSPARENT),
                        store: wgpu::StoreOp::Store,
                    },
                })],
                depth_stencil_attachment: Some(wgpu::RenderPassDepthStencilAttachment {
                    view: &t.id_depth,
                    depth_ops: Some(wgpu::Operations {
                        load: wgpu::LoadOp::Clear(1.0),
                        store: wgpu::StoreOp::Discard,
                    }),
                    stencil_ops: None,
                }),
                timestamp_writes: None,
                occlusion_query_set: None,
                multiview_mask: None,
            });
            pass.set_viewport(vp.x, vp.y, vp.w, vp.h, 0.0, 1.0);
            pass.set_bind_group(0, &self.globals_bg, &[]);
            pass.set_vertex_buffer(1, self.insts.buf.slice(..));
            pass.set_pipeline(&self.p.id);
            if p.cull.is_some() {
                self.draw_cull(&mut pass, false);
            }
            for (k, lod, r) in &p.draws {
                let Some(m) = self.meshes.get(&(*k, *lod)) else {
                    continue;
                };
                pass.set_vertex_buffer(0, m.faces.slice(..));
                pass.draw(0..m.n_faces, r.clone());
            }
        }
        let bytes = read_texture(&self.device, &self.queue, enc, &t.id);
        bytemuck::cast_slice::<u8, u32>(&bytes).to_vec()
    }

    /// ピクセル (x, y) の要素
    pub fn pick(&mut self, f: &Frame, size: (u32, u32), x: u32, y: u32) -> Option<ElementId> {
        if x >= size.0 || y >= size.1 {
            return None;
        }
        let ids = self.id_buffer(f, size);
        let v = ids[(y * size.0 + x) as usize];
        (v > 0).then(|| f.scene.items[v as usize - 1].id)
    }

    /// 描画先のテクスチャを RGBA8 で読み出す
    pub fn read_rgba(&self, tex: &wgpu::Texture) -> Vec<u8> {
        let enc = self.device.create_command_encoder(&Default::default());
        let mut px = read_texture(&self.device, &self.queue, enc, tex);
        if matches!(
            self.format,
            wgpu::TextureFormat::Bgra8Unorm | wgpu::TextureFormat::Bgra8UnormSrgb
        ) {
            px.chunks_mut(4).for_each(|c| c.swap(0, 2));
        }
        px
    }
}

/// 4 バイト/画素のテクスチャをバッファに写して読む(行の 256 バイト揃えを外す)
fn read_texture(
    device: &wgpu::Device,
    queue: &wgpu::Queue,
    mut enc: wgpu::CommandEncoder,
    tex: &wgpu::Texture,
) -> Vec<u8> {
    let (w, h) = (tex.width(), tex.height());
    let row = (w * 4).div_ceil(256) * 256;
    let buf = device.create_buffer(&wgpu::BufferDescriptor {
        label: Some("読み出し"),
        size: (row * h) as u64,
        usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
        mapped_at_creation: false,
    });
    enc.copy_texture_to_buffer(
        tex.as_image_copy(),
        wgpu::TexelCopyBufferInfo {
            buffer: &buf,
            layout: wgpu::TexelCopyBufferLayout {
                offset: 0,
                bytes_per_row: Some(row),
                rows_per_image: None,
            },
        },
        tex.size(),
    );
    queue.submit([enc.finish()]);
    let slice = buf.slice(..);
    slice.map_async(wgpu::MapMode::Read, |_| {});
    let _ = device.poll(wgpu::PollType::wait_indefinitely());
    let data = slice.get_mapped_range().expect("読み出し用に写した");
    let mut out = Vec::with_capacity((w * h * 4) as usize);
    for y in 0..h {
        let s = (y * row) as usize;
        out.extend_from_slice(&data[s..s + (w * 4) as usize]);
    }
    out
}

/// RGBA8 を PNG に書く
pub fn write_png(path: &std::path::Path, w: u32, h: u32, rgba: &[u8]) -> Result<()> {
    let err = |e: &dyn std::fmt::Display| RenderError::Png(format!("{}: {e}", path.display()));
    let file = std::fs::File::create(path).map_err(|e| err(&e))?;
    let mut enc = png::Encoder::new(std::io::BufWriter::new(file), w, h);
    enc.set_color(png::ColorType::Rgba);
    enc.set_depth(png::BitDepth::Eight);
    enc.write_header()
        .and_then(|mut wr| wr.write_image_data(rgba))
        .map_err(|e| err(&e))
}

/// 凸包(単調鎖)。反時計回り
fn convex_hull(mut p: Vec<[f64; 2]>) -> Vec<[f64; 2]> {
    p.sort_by(|a, b| a.partial_cmp(b).expect("有限"));
    p.dedup();
    if p.len() < 3 {
        return p;
    }
    let cross = |o: [f64; 2], a: [f64; 2], b: [f64; 2]| (a[0] - o[0]) * (b[1] - o[1]) - (a[1] - o[1]) * (b[0] - o[0]);
    let mut h: Vec<[f64; 2]> = Vec::new();
    for pass in 0..2 {
        let start = h.len();
        let it: Vec<_> = if pass == 0 {
            p.clone()
        } else {
            p.iter().rev().cloned().collect()
        };
        for q in it {
            while h.len() >= start + 2 && cross(h[h.len() - 2], h[h.len() - 1], q) <= 0.0 {
                h.pop();
            }
            h.push(q);
        }
        h.pop();
    }
    h
}
