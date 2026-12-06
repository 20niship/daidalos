// 2D: 図面と重ね表示。座標はピクセル(左上原点)、uv.x < 0 なら単色、そうでなければ文字のアトラス

struct U {
    size: vec4<f32>,
};

@group(0) @binding(0) var<uniform> u: U;
@group(0) @binding(1) var atlas: texture_2d<f32>;
@group(0) @binding(2) var samp: sampler;

struct VOut {
    @builtin(position) pos: vec4<f32>,
    @location(0) uv: vec2<f32>,
    @location(1) color: vec4<f32>,
};

@vertex
fn vs(@location(0) p: vec2<f32>, @location(1) uv: vec2<f32>, @location(2) c: vec4<f32>) -> VOut {
    var o: VOut;
    o.pos = vec4<f32>(p.x / u.size.x * 2.0 - 1.0, 1.0 - p.y / u.size.y * 2.0, 0.0, 1.0);
    o.uv = uv;
    o.color = c;
    return o;
}

@fragment
fn fs(v: VOut) -> @location(0) vec4<f32> {
    let a = textureSampleLevel(atlas, samp, max(v.uv, vec2<f32>(0.0)), 0.0).r;
    return vec4<f32>(v.color.rgb, v.color.a * select(a, 1.0, v.uv.x < 0.0));
}
