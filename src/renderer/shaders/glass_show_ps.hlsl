Texture2D u_tex : register(t0);
SamplerState u_samp : register(s0);

cbuffer GlassShowCb : register(b0) {
    float4 u_src;
    float4 u_lim;
    float2 u_size;
    float u_radius;
    float u_opacity;
    float u_saturate;
    float u_contrast;
    float u_fade;
    float u_bright;
    float u_feather;
    float3 _pad;
};

struct PsIn {
    float4 pos : SV_Position;
    float2 uv  : TEXCOORD0;
};

float4 at(float2 uv) {
    return u_tex.Sample(u_samp, clamp(uv, u_lim.xy, u_lim.zw));
}

float4 ps_main(PsIn input) : SV_Target {
    float3 c = at(lerp(u_src.xy, u_src.zw, input.uv)).rgb;
    float gray = dot(c, float3(0.299, 0.587, 0.114));
    c = lerp(float3(gray, gray, gray), c, u_saturate);
    c = clamp((c - 0.5) * u_contrast + 0.5, 0.0, 1.0);
    c = min(c * u_bright, float3(1.0, 1.0, 1.0));
    float rad = min(u_radius, min(u_size.x, u_size.y) * 0.5);
    float2 p = (input.uv - 0.5) * u_size;
    float2 q = abs(p) - u_size * 0.5 + rad;
    float d = length(max(q, float2(0.0, 0.0))) + min(max(q.x, q.y), 0.0) - rad;
    float a = clamp(0.5 - d, 0.0, 1.0) * u_opacity;
    if (u_fade > 0.0) {
        float t = clamp((1.0 - input.uv.y) * u_size.y / u_fade, 0.0, 1.0);
        a *= t * t * (3.0 - 2.0 * t);
    }
    if (u_feather > 0.0) {
        float x = input.uv.x * u_size.x;
        float t = clamp(min(x, u_size.x - x) / u_feather, 0.0, 1.0);
        a *= t * t * (3.0 - 2.0 * t);
    }
    return float4(c * a, a);
}
