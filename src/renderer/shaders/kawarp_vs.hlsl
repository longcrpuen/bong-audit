cbuffer KawarpCb : register(b0) {
    float u_blend;
    float u_time;
    float u_intensity;
    float u_scale;
    float u_saturation;
    float u_dim;
    float2 u_resolution;
    float u_contrast;
    float u_dither;
    float u_rotate;
    float u_alpha;
};

static const uint GRID = 64u;

struct VsOut {
    float4 pos  : SV_Position;
    float2 uv   : TEXCOORD0;
    float2 warp : TEXCOORD1;
};

float3 mod289_3(float3 x) { return x - floor(x * (1.0 / 289.0)) * 289.0; }
float2 mod289_2(float2 x) { return x - floor(x * (1.0 / 289.0)) * 289.0; }
float3 permute(float3 x) { return mod289_3(((x * 34.0) + 1.0) * x); }

float snoise(float2 v) {
    const float4 C = float4(0.211324865405187, 0.366025403784439, -0.577350269189626, 0.024390243902439);
    float2 i = floor(v + dot(v, C.yy));
    float2 x0 = v - i + dot(i, C.xx);
    float2 i1 = (x0.x > x0.y) ? float2(1.0, 0.0) : float2(0.0, 1.0);
    float4 x12 = x0.xyxy + C.xxzz;
    x12.xy -= i1;
    i = mod289_2(i);
    float3 p = permute(permute(i.y + float3(0.0, i1.y, 1.0)) + i.x + float3(0.0, i1.x, 1.0));
    float3 m = max(0.5 - float3(dot(x0, x0), dot(x12.xy, x12.xy), dot(x12.zw, x12.zw)), 0.0);
    m = m * m;
    m = m * m;
    float3 x = 2.0 * frac(p * C.www) - 1.0;
    float3 h = abs(x) - 0.5;
    float3 ox = floor(x + 0.5);
    float3 a0 = x - ox;
    m *= 1.79284291400159 - 0.85373472095314 * (a0 * a0 + h * h);
    float3 g;
    g.x = a0.x * x0.x + h.x * x0.y;
    g.yz = a0.yz * x12.xz + h.yz * x12.yw;
    return 130.0 * dot(m, g);
}

VsOut vs_main(uint vid : SV_VertexID) {
    uint k = vid % 6u;
    uint q = vid / 6u;
    float2 corner = float2(
        (k == 1u || k == 4u || k == 5u) ? 1.0 : 0.0,
        (k == 2u || k == 3u || k == 5u) ? 1.0 : 0.0
    );
    float2 p = (float2((float)(q % GRID), (float)(q / GRID)) + corner) / (float)GRID;

    VsOut o;
    o.uv = p;
    o.warp = float2(0.0, 0.0);
    if (u_intensity != 0.0) {
        float inv_scale = 1.0 / max(u_scale, 0.001);
        float2 uv = (o.uv - 0.5) * inv_scale + 0.5;
        if (u_rotate != 0.0) {
            float s = sin(u_rotate);
            float c = cos(u_rotate);
            float2 d = uv - 0.5;
            uv = float2(c * d.x - s * d.y, s * d.x + c * d.y) + 0.5;
        }
        float t = u_time * 0.05;
        float centerWeight = 1.0 - smoothstep(0.0, 0.7, length(uv - 0.5));
        float n1 = snoise(uv * 0.35 + float2(t, t * 0.7));
        float n2 = snoise(uv * 0.35 + float2(-t * 0.8, t * 0.5) + float2(50.0, 50.0));
        float n3 = snoise(uv * 0.9 + float2(t * 1.2, -t) + float2(100.0, 0.0));
        float n4 = snoise(uv * 0.9 + float2(-t, t * 1.1) + float2(0.0, 100.0));
        o.warp = float2(n1 * 0.65 + n3 * 0.35, n2 * 0.65 + n4 * 0.35) * centerWeight * u_intensity;
    }
    o.pos = float4(p.x * 2.0 - 1.0, 1.0 - p.y * 2.0, 0.0, 1.0);
    return o;
}
