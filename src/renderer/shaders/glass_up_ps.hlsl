Texture2D u_tex : register(t0);
SamplerState u_samp : register(s0);

cbuffer GlassPassCb : register(b0) {
    float4 u_src;
    float4 u_lim;
    float2 u_step;
    float2 _pad;
};

struct PsIn {
    float4 pos : SV_Position;
    float2 uv  : TEXCOORD0;
};

float4 at(float2 uv) {
    return u_tex.Sample(u_samp, clamp(uv, u_lim.xy, u_lim.zw));
}

float4 ps_main(PsIn input) : SV_Target {
    float2 uv = lerp(u_src.xy, u_src.zw, input.uv);
    float4 c = at(uv + float2(-u_step.x * 2.0, 0.0));
    c += at(uv + float2(-u_step.x, u_step.y)) * 2.0;
    c += at(uv + float2(0.0, u_step.y * 2.0));
    c += at(uv + float2(u_step.x, u_step.y)) * 2.0;
    c += at(uv + float2(u_step.x * 2.0, 0.0));
    c += at(uv + float2(u_step.x, -u_step.y)) * 2.0;
    c += at(uv + float2(0.0, -u_step.y * 2.0));
    c += at(uv + float2(-u_step.x, -u_step.y)) * 2.0;
    return c / 12.0;
}
