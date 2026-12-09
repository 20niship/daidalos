//! GPU 側のカリングと LOD 選択。要素の静的なデータ(変換・色・外接箱・スロット)は GPU に常駐させ、
//! 毎フレームはカメラ(`Params`)だけを送る。表示フィルタ・選択が変わったときだけ `vis` を作り直す。
//! 見える要素は compute シェーダがメッシュごとのインスタンス列へ詰め、間接描画の引数を書く。

use std::hash::{Hash, Hasher};

use daidalos_geom::{Aabb, Mesh, MeshLibrary};
use daidalos_view::ViewState;
use wgpu::util::DeviceExt;

use crate::{AttrHidden, Inst, Scene, gpu_geometry};

/// 外接箱の対角がこれ(ピクセル)より小さい要素は描かない(選択中は除く)
pub const MIN_PX: f32 = 1.5;

#[repr(C)]
#[derive(Clone, Copy, bytemuck::Pod, bytemuck::Zeroable)]
struct GItem {
    m: [[f32; 4]; 3],
    color: [f32; 4],
    bmin: [f32; 3],
    slot: u32,
    bmax: [f32; 3],
    _p: u32,
}

#[repr(C)]
#[derive(Clone, Copy, bytemuck::Pod, bytemuck::Zeroable)]
struct GSlot {
    bmin: [f32; 3],
    offs: u32,
    ext: [f32; 3],
    nfv: u32,
    fv0: u32,
    nev: u32,
    ev0: u32,
    _p: u32,
}

#[repr(C)]
#[derive(Clone, Copy, bytemuck::Pod, bytemuck::Zeroable)]
pub struct Params {
    pub planes: [[f32; 4]; 6],
    pub eye: [f32; 4],
    pub clip_min: [f32; 4],
    pub clip_max: [f32; 4],
    pub sel: [f32; 4],
    pub n: u32,
    pub ns: u32,
    pub k: f32,
    pub min_px: f32,
}

pub struct CullPipes {
    pub cull: wgpu::ComputePipeline,
    pub fin: wgpu::ComputePipeline,
    layout: wgpu::BindGroupLayout,
}

impl CullPipes {
    pub fn new(device: &wgpu::Device) -> CullPipes {
        let sm = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("cull"),
            source: wgpu::ShaderSource::Wgsl(include_str!("cull.wgsl").into()),
        });
        let entry = |binding, ty| wgpu::BindGroupLayoutEntry {
            binding,
            visibility: wgpu::ShaderStages::COMPUTE,
            ty: wgpu::BindingType::Buffer {
                ty,
                has_dynamic_offset: false,
                min_binding_size: None,
            },
            count: None,
        };
        let ro = wgpu::BufferBindingType::Storage { read_only: true };
        let rw = wgpu::BufferBindingType::Storage { read_only: false };
        let layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("cull"),
            entries: &[
                entry(0, wgpu::BufferBindingType::Uniform),
                entry(1, ro),
                entry(2, ro),
                entry(3, ro),
                entry(4, rw),
                entry(5, rw),
                entry(6, rw),
                entry(7, rw),
            ],
        });
        let pl = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: None,
            bind_group_layouts: &[Some(&layout)],
            immediate_size: 0,
        });
        let mk = |entry_point| {
            device.create_compute_pipeline(&wgpu::ComputePipelineDescriptor {
                label: Some(entry_point),
                layout: Some(&pl),
                module: &sm,
                entry_point: Some(entry_point),
                compilation_options: Default::default(),
                cache: None,
            })
        };
        CullPipes {
            cull: mk("cull"),
            fin: mk("fin"),
            layout,
        }
    }
}

/// シーン(+ メッシュライブラリ)ごとに作る GPU 常駐データ
pub struct Cull {
    pub rev: u64,
    pub n: u32,
    pub ns: u32,
    vis_key: u64,
    params: wgpu::Buffer,
    vis: wgpu::Buffer,
    counts: wgpu::Buffer,
    pub detail: wgpu::Buffer,
    pub boxes: wgpu::Buffer,
    pub args: wgpu::Buffer,
    pub arena_faces: wgpu::Buffer,
    pub arena_edges: wgpu::Buffer,
    stage: wgpu::Buffer,
    bg: wgpu::BindGroup,
    /// `stage` に写した数を `Renderer::wait` で読む
    pub pending: bool,
    /// 要素の色(VG の上書きを掛け直すために CPU 側にも持つ)
    items_buf: wgpu::Buffer,
    items: Vec<GItem>,
    colored: bool,
}

/// `Cull::stats` の結果
#[derive(Clone, Copy, Debug, Default)]
pub struct CullStats {
    pub boxed: u32,
    pub drawn: u32,
    pub triangles: u32,
}

impl Cull {
    /// GPU の上限に収まらないシーンは `None`(CPU の経路で描く)
    pub fn build(device: &wgpu::Device, pipes: &CullPipes, scene: &Scene, library: &MeshLibrary) -> Option<Cull> {
        let n = scene.items.len();
        let ns = scene.meshes.len();
        let lim = device.limits();
        let cap = lim.max_storage_buffer_binding_size.min(lim.max_buffer_size) as usize;
        if n == 0 || n * size_of::<Inst>() > cap || n * size_of::<GItem>() > cap {
            return None;
        }
        // 面・輪郭の頂点は全スロット分を 1 本のバッファに並べる(`first_vertex` で選ぶ)
        let (mut faces, mut edges) = (Vec::<[f32; 6]>::new(), Vec::<[f32; 3]>::new());
        let mut slots = Vec::with_capacity(ns + 1);
        let mut offs = 0u32;
        let mut count = vec![0u32; ns];
        for it in &scene.items {
            count[it.slot as usize] += 1;
        }
        let unit = Aabb {
            min: [0.0; 3],
            max: [1.0; 3],
        };
        let metas = scene
            .meshes
            .iter()
            .enumerate()
            .map(|(s, k)| (library.get(*k), count[s]))
            .chain(Some((Some(std::sync::Arc::new(Mesh::cuboid(&unit))), 0)));
        for (i, (m, c)) in metas.enumerate() {
            let (b, f, e) = match &m {
                Some(m) => {
                    let (f, e) = gpu_geometry(m);
                    (m.bounds(), f, e)
                }
                None => (unit, vec![], vec![]),
            };
            let bmin = b.min.map(|v| v as f32);
            let ext = [0, 1, 2].map(|k| (b.max[k] - b.min[k]) as f32);
            slots.push(GSlot {
                bmin,
                offs,
                ext,
                nfv: f.len() as u32,
                fv0: faces.len() as u32,
                nev: e.len() as u32,
                ev0: edges.len() as u32,
                _p: 0,
            });
            faces.extend(f);
            edges.extend(e);
            if i < ns {
                offs += c;
            }
        }
        let items: Vec<GItem> = scene
            .items
            .iter()
            .map(|it| GItem {
                m: it.transform,
                color: it
                    .tint
                    .map_or_else(|| crate::linear(scene.base_color(it)), crate::linear),
                bmin: it.bounds.min.map(|v| v as f32),
                slot: it.slot,
                bmax: it.bounds.max.map(|v| v as f32),
                _p: 0,
            })
            .collect();
        let init = |label, data: &[u8], usage| {
            device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
                label: Some(label),
                contents: data,
                usage,
            })
        };
        let empty = |label, size: u64, usage| {
            device.create_buffer(&wgpu::BufferDescriptor {
                label: Some(label),
                size: size.max(16),
                usage,
                mapped_at_creation: false,
            })
        };
        use wgpu::BufferUsages as U;
        let items_buf = init("items", bytemuck::cast_slice(&items), U::STORAGE | U::COPY_DST);
        let slots_buf = init("slots", bytemuck::cast_slice(&slots), U::STORAGE);
        let vis = empty("vis", n as u64 * 4, U::STORAGE | U::COPY_DST);
        let counts = empty("counts", (ns as u64 + 3) * 4, U::STORAGE | U::COPY_DST | U::COPY_SRC);
        let inst_usage = U::STORAGE | U::VERTEX;
        let detail = empty("detail", (n * size_of::<Inst>()) as u64, inst_usage);
        let boxes = empty("boxes", (n * size_of::<Inst>()) as u64, inst_usage);
        let args = empty("args", (ns as u64 + 1) * 32, U::STORAGE | U::INDIRECT);
        let params = empty("params", size_of::<Params>() as u64, U::UNIFORM | U::COPY_DST);
        let stage = empty("stats", 16, U::COPY_DST | U::MAP_READ);
        let arena_faces = init("面の頂点", bytemuck::cast_slice(&faces), U::VERTEX);
        let arena_edges = init("輪郭の頂点", bytemuck::cast_slice(&edges), U::VERTEX);
        fn e(binding: u32, b: &wgpu::Buffer) -> wgpu::BindGroupEntry<'_> {
            wgpu::BindGroupEntry {
                binding,
                resource: b.as_entire_binding(),
            }
        }
        let bg = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("cull"),
            layout: &pipes.layout,
            entries: &[
                e(0, &params),
                e(1, &items_buf),
                e(2, &vis),
                e(3, &slots_buf),
                e(4, &counts),
                e(5, &detail),
                e(6, &boxes),
                e(7, &args),
            ],
        });
        Some(Cull {
            items_buf,
            items,
            colored: false,
            rev: scene.rev,
            n: n as u32,
            ns: ns as u32,
            vis_key: u64::MAX,
            params,
            vis,
            counts,
            detail,
            boxes,
            args,
            arena_faces,
            arena_edges,
            stage,
            bg,
            pending: false,
        })
    }

    /// 表示フィルタと選択が前回と同じなら何もしない。変わったら `vis` を作り直して送る(1 回の O(N))
    pub fn update_vis(&mut self, queue: &wgpu::Queue, scene: &Scene, view: &ViewState) {
        let key = vis_key(view);
        if key == self.vis_key {
            return;
        }
        self.vis_key = key;
        let attr = AttrHidden::new(scene, view);
        let mut vis: Vec<u32> = scene.items.iter().map(|it| attr.item_hidden(it) as u32).collect();
        // items は ID 順なので、ID 集合は二分探索で引く(要素ごとに集合を引かない)
        let find = |id| scene.items.binary_search_by_key(&id, |it| it.id).ok();
        for id in &view.hidden {
            if let Some(i) = find(*id) {
                vis[i] |= 1;
            }
        }
        if let Some(iso) = &view.isolated {
            let keep: Vec<(usize, u32)> = iso
                .iter()
                .filter_map(|id| find(*id))
                .map(|i| {
                    (
                        i,
                        attr.item_hidden(&scene.items[i]) as u32 | view.hidden.contains(&scene.items[i].id) as u32,
                    )
                })
                .collect();
            vis.iter_mut().for_each(|v| *v = 1);
            for (i, h) in keep {
                vis[i] = h;
            }
        }
        for id in &view.filter_hidden {
            if let Some(i) = find(*id) {
                vis[i] |= 1;
            }
        }
        for id in &view.selection {
            if let Some(i) = find(*id) {
                vis[i] |= 2;
            }
        }
        // VG・フィルタの色の上書き(シーンのカテゴリ色と tint はフレームごとにビューアが書き換える)
        let colored = view.ext.has_color_overrides();
        if colored || self.colored {
            for (g, it) in self.items.iter_mut().zip(&scene.items) {
                g.color = it
                    .tint
                    .map_or_else(|| crate::linear(scene.base_color(it)), crate::linear);
            }
            queue.write_buffer(&self.items_buf, 0, bytemuck::cast_slice(&self.items));
            self.colored = colored;
        }
        queue.write_buffer(&self.vis, 0, bytemuck::cast_slice(&vis));
    }

    /// カメラの値を送り、compute を記録する
    pub fn encode(&mut self, queue: &wgpu::Queue, enc: &mut wgpu::CommandEncoder, pipes: &CullPipes, p: &Params) {
        queue.write_buffer(&self.params, 0, bytemuck::bytes_of(p));
        enc.clear_buffer(&self.counts, 0, None);
        {
            let mut pass = enc.begin_compute_pass(&Default::default());
            pass.set_bind_group(0, &self.bg, &[]);
            pass.set_pipeline(&pipes.cull);
            pass.dispatch_workgroups(self.n.div_ceil(256), 1, 1);
            pass.set_pipeline(&pipes.fin);
            pass.dispatch_workgroups((self.ns + 1).div_ceil(64), 1, 1);
        }
        enc.copy_buffer_to_buffer(&self.counts, self.ns as u64 * 4, &self.stage, 0, 12);
        self.pending = true;
    }

    /// `encode` を含む submit が終わった後に呼ぶ
    pub fn read_stats(&mut self, device: &wgpu::Device) -> Option<CullStats> {
        if !std::mem::take(&mut self.pending) {
            return None;
        }
        let slice = self.stage.slice(..);
        slice.map_async(wgpu::MapMode::Read, |_| {});
        let _ = device.poll(wgpu::PollType::wait_indefinitely());
        let v: [u32; 3] = {
            let d = slice.get_mapped_range().ok()?;
            let w: &[u32] = bytemuck::cast_slice(&d[..12]);
            [w[0], w[1], w[2]]
        };
        self.stage.unmap();
        Some(CullStats {
            boxed: v[0],
            drawn: v[1],
            triangles: v[2],
        })
    }
}

/// 表示フィルタ・選択の指紋。同じなら `vis` は作り直さない
fn vis_key(v: &ViewState) -> u64 {
    let mut h = std::collections::hash_map::DefaultHasher::new();
    v.hidden.hash(&mut h);
    v.isolated.hash(&mut h);
    v.selection.hash(&mut h);
    v.hidden_categories.hash(&mut h);
    v.hidden_levels.hash(&mut h);
    v.hidden_systems.hash(&mut h);
    v.filter_hidden.hash(&mut h);
    v.ext.detail.hash(&mut h);
    if v.ext.has_color_overrides() {
        format!("{:?}{:?}", v.ext.vg, v.ext.filters).hash(&mut h);
    }
    h.finish()
}
