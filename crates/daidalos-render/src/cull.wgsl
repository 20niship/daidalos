// GPU 側のカリングと LOD 選択。全要素を 1 スレッドずつ見て、見える要素だけをメッシュごと(詳細)/ 箱で 1 本にまとめたインスタンス列へ詰め、
// 間接描画の引数(instance_count 他)を書く。CPU は要素数に比例する仕事をしない。

struct Item {
    m0: vec4<f32>,
    m1: vec4<f32>,
    m2: vec4<f32>,
    color: vec4<f32>,
    bmin: vec3<f32>,
    slot: u32,
    bmax: vec3<f32>,
    p: u32,
};

struct Slot {
    bmin: vec3<f32>,
    offs: u32,
    ext: vec3<f32>,
    nfv: u32,
    fv0: u32,
    nev: u32,
    ev0: u32,
    p: u32,
};

struct Inst {
    m0: vec4<f32>,
    m1: vec4<f32>,
    m2: vec4<f32>,
    color: vec4<f32>,
    id: u32,
    flags: u32,
    p0: u32,
    p1: u32,
};

struct Params {
    planes: array<vec4<f32>, 6>,
    eye: vec4<f32>,
    clip_min: vec4<f32>,
    clip_max: vec4<f32>,
    sel: vec4<f32>,
    n: u32,
    ns: u32,
    // 1 ピクセルあたりの画面の高さ換算: 画面上の大きさ(px) = 大きさ * k / 視点からの距離
    k: f32,
    min_px: f32,
};

@group(0) @binding(0) var<uniform> p: Params;
@group(0) @binding(1) var<storage, read> items: array<Item>;
// bit0: 非表示、bit1: 選択
@group(0) @binding(2) var<storage, read> vis: array<u32>;
// ns + 1 個。最後は箱用の単位立方体
@group(0) @binding(3) var<storage, read> slots: array<Slot>;
// [0, ns): スロットごとの数、ns: 箱の数、ns + 1: 描画数、ns + 2: 三角形数
@group(0) @binding(4) var<storage, read_write> counts: array<atomic<u32>>;
@group(0) @binding(5) var<storage, read_write> detail: array<Inst>;
@group(0) @binding(6) var<storage, read_write> boxes: array<Inst>;
// 面の引数 (ns + 1) 個の後ろに輪郭の引数 (ns + 1) 個。1 個 = vertex_count, instance_count, first_vertex, first_instance
@group(0) @binding(7) var<storage, read_write> args: array<u32>;

@compute @workgroup_size(256)
fn cull(@builtin(global_invocation_id) gid: vec3<u32>) {
    let i = gid.x;
    if i >= p.n {
        return;
    }
    let v = vis[i];
    if (v & 1u) != 0u {
        return;
    }
    let it = items[i];
    if p.clip_min.w > 0.5 && (any(it.bmax < p.clip_min.xyz) || any(it.bmin > p.clip_max.xyz)) {
        return;
    }
    for (var k = 0u; k < 6u; k++) {
        let pl = p.planes[k];
        let c = select(it.bmin, it.bmax, pl.xyz >= vec3<f32>(0.0));
        if dot(pl.xyz, c) + pl.w < 0.0 {
            return;
        }
    }
    let sel = (v & 2u) != 0u;
    let size = distance(it.bmin, it.bmax);
    let dist = distance((it.bmin + it.bmax) * 0.5, p.eye.xyz);
    // 小さすぎる要素は描かない(選択中は除く)
    if !sel && size * p.k < p.min_px * dist {
        return;
    }
    let color = select(it.color, p.sel, sel);
    let flags = select(0u, 1u, sel);
    let s = slots[it.slot];
    if size < dist * 0.01 {
        // 遠景: 詳細メッシュの外接箱 = 単位立方体を s.bmin, s.ext で変形したもの
        let ext = s.ext;
        var o: Inst;
        o.m0 = vec4<f32>(it.m0.xyz * ext, dot(it.m0.xyz, s.bmin) + it.m0.w);
        o.m1 = vec4<f32>(it.m1.xyz * ext, dot(it.m1.xyz, s.bmin) + it.m1.w);
        o.m2 = vec4<f32>(it.m2.xyz * ext, dot(it.m2.xyz, s.bmin) + it.m2.w);
        o.color = color;
        o.id = i + 1u;
        o.flags = flags;
        boxes[atomicAdd(&counts[p.ns], 1u)] = o;
    } else {
        var o: Inst;
        o.m0 = it.m0;
        o.m1 = it.m1;
        o.m2 = it.m2;
        o.color = color;
        o.id = i + 1u;
        o.flags = flags;
        detail[s.offs + atomicAdd(&counts[it.slot], 1u)] = o;
    }
}

// 間接描画の引数を作る。スロット + 箱で ns + 1 スレッド
@compute @workgroup_size(64)
fn fin(@builtin(global_invocation_id) gid: vec3<u32>) {
    let t = gid.x;
    if t > p.ns {
        return;
    }
    let s = slots[t];
    let c = atomicLoad(&counts[t]);
    let f = t * 4u;
    let e = (p.ns + 1u + t) * 4u;
    args[f] = s.nfv;
    args[f + 1u] = c;
    args[f + 2u] = s.fv0;
    args[f + 3u] = s.offs;
    args[e] = s.nev;
    args[e + 1u] = c;
    args[e + 2u] = s.ev0;
    args[e + 3u] = s.offs;
    atomicAdd(&counts[p.ns + 1u], c);
    atomicAdd(&counts[p.ns + 2u], c * (s.nfv / 3u));
}
