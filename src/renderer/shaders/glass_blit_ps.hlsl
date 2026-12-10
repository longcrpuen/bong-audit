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

float4 ps_main(PsIn input) : SV_Target {
    float2 uv = clamp(lerp(u_src.xy, u_src.zw, input.uv), u_lim.xy, u_lim.zw);
    return u_tex.Sample(u_samp, uv);
}
