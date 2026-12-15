Texture2D u_a : register(t0);
Texture2D u_b : register(t1);
SamplerState u_samp : register(s0);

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

struct PsIn {
    float4 pos  : SV_Position;
    float2 uv   : TEXCOORD0;
    float2 warp : TEXCOORD1;
};

float hash(float3 p) {
    p = frac(p * 0.1031);
    p += dot(p, p.zyx + 31.32);
    return frac((p.x + p.y) * p.z);
}

float4 ps_main(PsIn input) : SV_Target {
    float inv_scale = 1.0 / max(u_scale, 0.001);
    float2 uv = (input.uv - 0.5) * inv_scale + 0.5;
    if (u_rotate != 0.0) {
        float s = sin(u_rotate);
        float c = cos(u_rotate);
        float2 d = uv - 0.5;
        uv = float2(c * d.x - s * d.y, s * d.x + c * d.y) + 0.5;
    }
    float2 w = clamp(uv + input.warp, 0.0, 1.0);

    float3 color = lerp(u_b.Sample(u_samp, w).rgb, u_a.Sample(u_samp, w).rgb, u_blend);

    float2 c = input.uv - 0.5;
    color *= 1.0 - dot(c, c) * 0.3;
    float gray = dot(color, float3(0.299, 0.587, 0.114));
    color = lerp(float3(gray, gray, gray), color, u_saturation);
    color = (color - 0.5) * u_contrast + 0.5;
    color *= u_dim;
    color += (hash(float3(floor(input.uv * u_resolution), floor(u_time * 30.0))) - 0.5) * u_dither;
    color = saturate(color);
    return float4(color * u_alpha, u_alpha);
}
