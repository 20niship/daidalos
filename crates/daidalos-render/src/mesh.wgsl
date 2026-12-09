// 3D: 背景・地面・要素(面・エッジ・ID)・線。色はすべて線形(sRGB の変換は CPU 側)

struct Globals {
    view_proj: mat4x4<f32>,
    eye: vec4<f32>,
    // 断面ボックス。clip_min.w > 0.5 で有効
    clip_min: vec4<f32>,
    clip_max: vec4<f32>,
    // x: 面の描き方(0 陰影, 1 白塗り, 2 半透明), y: 半透明の不透明度, z: エッジを視点へ寄せる割合
    face: vec4<f32>,
    edge: vec4<f32>,
    selected: vec4<f32>,
    // xy: 中心, z: 高さ, w: 半径
    ground: vec4<f32>,
    sun: vec4<f32>,
};

@group(0) @binding(0) var<uniform> g: Globals;

struct Inst {
    @location(2) m0: vec4<f32>,
    @location(3) m1: vec4<f32>,
    @location(4) m2: vec4<f32>,
    @location(5) color: vec4<f32>,
    @location(6) id: u32,
    @location(7) flags: u32,
};

struct VOut {
    @builtin(position) pos: vec4<f32>,
    @location(0) world: vec3<f32>,
    @location(1) normal: vec3<f32>,
    @location(2) color: vec4<f32>,
    @location(3) @interpolate(flat) id: u32,
    @location(4) @interpolate(flat) flags: u32,
};

fn xf(i: Inst, p: vec3<f32>, w: f32) -> vec3<f32> {
    let q = vec4<f32>(p, w);
    return vec3<f32>(dot(i.m0, q), dot(i.m1, q), dot(i.m2, q));
}

fn clipped(w: vec3<f32>) -> bool {
    return g.clip_min.w > 0.5 && (any(w < g.clip_min.xyz) || any(w > g.clip_max.xyz));
}

@vertex
fn vs_mesh(@location(0) p: vec3<f32>, @location(1) n: vec3<f32>, i: Inst) -> VOut {
    var o: VOut;
    let w = xf(i, p, 1.0);
    o.pos = g.view_proj * vec4<f32>(w, 1.0);
    o.world = w;
    o.normal = normalize(xf(i, n, 0.0));
    o.color = i.color;
    o.id = i.id;
    o.flags = i.flags;
    return o;
}

@fragment
fn fs_mesh(v: VOut, @builtin(front_facing) front: bool) -> @location(0) vec4<f32> {
    if clipped(v.world) {
        discard;
    }
    let sel = (v.flags & 1u) != 0u;
    if g.face.x == 1.0 && !sel {
        return vec4<f32>(0.93, 0.93, 0.92, 1.0);
    }
    var n = normalize(v.normal);
    if !front {
        n = -n;
    }
    // 半球光 + 太陽(factory-3d.html と同じ向き)
    let sky = vec3<f32>(0.74, 0.80, 0.88);
    let gnd = vec3<f32>(0.10, 0.11, 0.13);
    let hemi = mix(gnd, sky, n.z * 0.5 + 0.5) * 0.85;
    let sdir = select(vec3<f32>(-0.48, 0.36, 0.72), g.sun.xyz, g.sun.w > 0.5);
    let sun = max(dot(n, normalize(sdir)), 0.0) * 0.75;
    var rgb = v.color.rgb * (hemi + vec3<f32>(sun));
    var a = 1.0;
    if g.face.x == 2.0 && !sel {
        a = g.face.y;
    }
    return vec4<f32>(rgb, a);
}

@fragment
fn fs_id(v: VOut) -> @location(0) u32 {
    if clipped(v.world) {
        discard;
    }
    return v.id;
}

@vertex
fn vs_edge(@location(0) p: vec3<f32>, i: Inst) -> VOut {
    var o: VOut;
    var w = xf(i, p, 1.0);
    o.world = w;
    // 面と同じ深さで隠れないよう、視点へ少し寄せる
    w = w + (g.eye.xyz - w) * g.face.z;
    o.pos = g.view_proj * vec4<f32>(w, 1.0);
    o.normal = vec3<f32>(0.0, 0.0, 1.0);
    o.color = select(g.edge, g.selected, (i.flags & 1u) != 0u);
    o.id = i.id;
    o.flags = i.flags;
    return o;
}

@fragment
fn fs_flat(v: VOut) -> @location(0) vec4<f32> {
    if clipped(v.world) {
        discard;
    }
    return v.color;
}

@vertex
fn vs_line(@location(0) p: vec3<f32>, @location(1) c: vec4<f32>) -> VOut {
    var o: VOut;
    o.world = p;
    let w = p + (g.eye.xyz - p) * g.face.z;
    o.pos = g.view_proj * vec4<f32>(w, 1.0);
    o.normal = vec3<f32>(0.0, 0.0, 1.0);
    o.color = c;
    o.id = 0u;
    o.flags = 0u;
    return o;
}

@fragment
fn fs_line(v: VOut) -> @location(0) vec4<f32> {
    return v.color;
}

struct BgOut {
    @builtin(position) pos: vec4<f32>,
    @location(0) t: f32,
};

@vertex
fn vs_bg(@builtin(vertex_index) i: u32) -> BgOut {
    let uv = vec2<f32>(f32((i << 1u) & 2u), f32(i & 2u));
    var o: BgOut;
    o.pos = vec4<f32>(uv * 2.0 - 1.0, 0.0, 1.0);
    o.t = 1.0 - uv.y;
    return o;
}

fn lin(c: vec3<f32>) -> vec3<f32> {
    return pow(c, vec3<f32>(2.2));
}

// 空のグラデーション #5d7186 → #9fb0c1(45%)→ #e4e9ee
@fragment
fn fs_bg(v: BgOut) -> @location(0) vec4<f32> {
    let a = lin(vec3<f32>(0.365, 0.443, 0.525));
    let b = lin(vec3<f32>(0.624, 0.690, 0.757));
    let c = lin(vec3<f32>(0.894, 0.914, 0.933));
    let t = v.t;
    let rgb = select(mix(b, c, (t - 0.45) / 0.55), mix(a, b, t / 0.45), t < 0.45);
    return vec4<f32>(rgb, 1.0);
}

@vertex
fn vs_ground(@builtin(vertex_index) i: u32) -> VOut {
    let c = array<vec2<f32>, 6>(
        vec2<f32>(-1.0, -1.0), vec2<f32>(1.0, -1.0), vec2<f32>(1.0, 1.0),
        vec2<f32>(-1.0, -1.0), vec2<f32>(1.0, 1.0), vec2<f32>(-1.0, 1.0),
    );
    let w = vec3<f32>(g.ground.xy + c[i] * g.ground.w, g.ground.z);
    var o: VOut;
    o.pos = g.view_proj * vec4<f32>(w, 1.0);
    o.world = w;
    o.normal = vec3<f32>(0.0, 0.0, 1.0);
    o.color = vec4<f32>(0.0);
    o.id = 0u;
    o.flags = 0u;
    return o;
}

// 地面 #c9cfd6。10 m ごとの薄い格子、縁は背景へ溶かす
@fragment
fn fs_ground(v: VOut) -> @location(0) vec4<f32> {
    let base = lin(vec3<f32>(0.788, 0.812, 0.839));
    let f = abs(fract(v.world.xy / 10.0 + 0.5) - 0.5) * 10.0;
    let w = fwidth(v.world.xy) * 1.2;
    let line = 1.0 - min(min(f.x / max(w.x, 1e-4), f.y / max(w.y, 1e-4)), 1.0);
    let rgb = mix(base, base * 0.88, line * 0.6);
    let r = length(v.world.xy - g.ground.xy) / g.ground.w;
    let a = 1.0 - smoothstep(0.55, 1.0, r);
    return vec4<f32>(rgb, a);
}
