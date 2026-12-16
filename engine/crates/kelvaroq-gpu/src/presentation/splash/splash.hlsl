// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later

// The launch window: its background card, the glow behind the K and the K
// itself, lit as the website lights it (three lights, a soft room around
// it, ACES tone mapping, sRGB). Every output is premultiplied by alpha.

cbuffer Frame : register(b0)
{
    float4x4 model;
    float4x4 view_proj;
    float4 glow;        // xyz: centre (world), w: size
    float4 params;      // x: glow opacity, y: seconds
    float4 viewport;    // xy: pixels, z: the top right corner's cut, w: border width (pixels)
    float4 card;        // xy: the K's centre on the card (0-1), zw: the accent bar on its top edge (pixels)
};

static const float PI = 3.14159265;

float3 linear_from_srgb(float3 c)
{
    return c <= 0.04045 ? c / 12.92 : pow((c + 0.055) / 1.055, 2.4);
}

float3 srgb_from_linear(float3 c)
{
    c = saturate(c);
    return c <= 0.0031308 ? c * 12.92 : 1.055 * pow(c, 1.0 / 2.4) - 0.055;
}

float3 hex(uint rgb)
{
    return linear_from_srgb(float3((rgb >> 16) & 255, (rgb >> 8) & 255, rgb & 255) / 255.0);
}

// three.js ACESFilmicToneMapping, exposure 0.95.
float3 aces(float3 color)
{
    color *= 0.95 / 0.6;
    float3 v = float3(0.59719, 0.07600, 0.02840) * color.r
             + float3(0.35458, 0.90834, 0.13383) * color.g
             + float3(0.04823, 0.01566, 0.83777) * color.b;
    float3 a = v * (v + 0.0245786) - 0.000090537;
    float3 b = v * (0.983729 * v + 0.4329510) + 0.238081;
    v = a / b;
    float3 o = float3(1.60475, -0.10208, -0.00327) * v.r
             + float3(-0.53108, 1.10813, -0.07276) * v.g
             + float3(-0.07367, -0.00605, 1.07602) * v.b;
    return saturate(o);
}

float hash(float2 p)
{
    return frac(sin(dot(p, float2(12.9898, 78.233))) * 43758.5453);
}

// ---------------------------------------------------------------- card

struct Plain
{
    float4 pos : SV_Position;
    float2 uv : TEXCOORD0;
};

Plain card_vs(uint id : SV_VertexID)
{
    Plain o;
    float2 uv = float2((id << 1) & 2, id & 2);
    o.pos = float4(uv * float2(2, -2) + float2(-1, 1), 0, 1);
    o.uv = uv;
    return o;
}

float4 card_ps(Plain i) : SV_Target
{
    float2 size = viewport.xy;
    float2 p = i.pos.xy;
    // The design's dialog: square, its top right corner cut at 45 degrees.
    float2 c = p - size * 0.5;
    float2 h = size * 0.5;
    float2 q = abs(c) - h;
    float d = length(max(q, 0)) + min(max(q.x, q.y), 0);
    d = max(d, (c.x - c.y - (h.x + h.y - viewport.z)) * 0.70710678);
    float alpha = saturate(0.5 - d);
    // The site's night: #060b17, lifted to #101c30 around the K.
    float2 k = card.xy * size;
    float far = length((p - k) / size.y);
    float3 col = lerp(float3(16, 28, 48) / 255, float3(6, 11, 23) / 255, smoothstep(0.0, 0.9, far));
    // A violet haze low on the right, a teal one low on the left.
    col += float3(54, 63, 110) / 255 * 0.16 * saturate(1 - length((p - float2(1.0, 1.1) * size) / size.y) * 1.3);
    col += float3(120, 216, 215) / 255 * 0.04 * saturate(1 - length((p - float2(0.0, 1.05) * size) / size.y) * 1.5);
    // The site's hairline round the card.
    float rim = saturate(d + viewport.w + 0.5);
    col = lerp(col, float3(240, 245, 250) / 255, 0.10 * rim);
    // The accent bar on the top edge, its right end cut (the design's tab).
    float tab = saturate(card.z - p.x - p.y + 0.5) * step(p.y, card.w);
    col = lerp(col, float3(143, 245, 157) / 255, tab);
    col += (hash(p) - 0.5) / 255;
    return float4(col * alpha, alpha);
}

// ---------------------------------------------------------------- glow

Plain glow_vs(uint id : SV_VertexID)
{
    static const float2 corner[6] = { float2(-1, -1), float2(-1, 1), float2(1, 1), float2(-1, -1), float2(1, 1), float2(1, -1) };
    Plain o;
    float2 c = corner[id];
    float3 w = glow.xyz + float3(c * glow.w * 0.5, 0);
    o.pos = mul(view_proj, float4(w, 1));
    o.uv = c;
    return o;
}

float4 glow_ps(Plain i) : SV_Target
{
    // The site's radial gradient (a canvas one: its stops interpolated
    // premultiplied): mint 0.55, teal 0.18 at 35 %, clear at the edge.
    float r = saturate(length(i.uv));
    float4 a = float4(float3(143, 245, 157) / 255 * 0.55, 0.55);
    float4 b = float4(float3(120, 216, 215) / 255 * 0.18, 0.18);
    float4 g = r < 0.35 ? lerp(a, b, r / 0.35) : lerp(b, 0, (r - 0.35) / 0.65);
    float3 rgb = g.rgb / max(g.a, 1e-4);
    // Added as three.js adds a sprite: its colour tone mapped, by alpha.
    float3 col = srgb_from_linear(aces(linear_from_srgb(rgb)));
    return float4(col * g.a * params.x, 0);
}

// ---------------------------------------------------------------- mark

struct MarkIn
{
    float3 pos : POSITION;
    float3 normal : NORMAL;
    float material : TEXCOORD0;
};

struct MarkOut
{
    float4 pos : SV_Position;
    float3 world : TEXCOORD0;
    float3 normal : TEXCOORD1;
    float material : TEXCOORD2;
};

MarkOut mark_vs(MarkIn i)
{
    MarkOut o;
    float4 w = mul(model, float4(i.pos, 1));
    o.world = w.xyz;
    o.normal = mul((float3x3)model, i.normal);
    o.pos = mul(view_proj, w);
    o.material = i.material;
    return o;
}

float d_ggx(float a, float nh)
{
    float a2 = a * a;
    float d = nh * nh * (a2 - 1) + 1;
    return a2 / (PI * d * d);
}

float v_smith(float a, float nl, float nv)
{
    float a2 = a * a;
    float gv = nl * sqrt(a2 + (1 - a2) * nv * nv);
    float gl = nv * sqrt(a2 + (1 - a2) * nl * nl);
    return 0.5 / max(gv + gl, 1e-6);
}

float3 f_schlick(float3 f0, float f90, float vh)
{
    float f = exp2((-5.55473 * vh - 6.98316) * vh);
    return f0 * (1 - f) + f90 * f;
}

float3 brdf_ggx(float3 l, float3 v, float3 n, float3 f0, float rough)
{
    float a = rough * rough;
    float3 h = normalize(l + v);
    float nl = saturate(dot(n, l));
    float nv = saturate(dot(n, v));
    float nh = saturate(dot(n, h));
    float vh = saturate(dot(v, h));
    return f_schlick(f0, 1, vh) * (v_smith(a, nl, nv) * d_ggx(a, nh));
}

// A soft room around the mark (the site's environment, ×0.32): light
// walls, a big soft light overhead, two at the sides; wider when rough.
float3 room(float3 d, float rough)
{
    float k = lerp(60.0, 3.0, saturate(rough * 1.4));
    float keep = (k + 1) / 61.0;
    float3 c = lerp(float3(0.30, 0.32, 0.36), float3(0.62, 0.64, 0.68), saturate(d.y * 0.5 + 0.5));
    c += 6.0 * keep * pow(saturate(dot(d, normalize(float3(-0.30, 0.90, 0.35)))), k);
    c += 3.5 * keep * pow(saturate(dot(d, normalize(float3(0.95, 0.25, 0.20)))), k);
    c += 2.5 * keep * pow(saturate(dot(d, normalize(float3(-0.95, 0.05, -0.30)))), k);
    return c * 0.32;
}

// Karis's fit of the split-sum's scale and bias.
float2 env_brdf(float rough, float nv)
{
    float4 c0 = float4(-1, -0.0275, -0.572, 0.022);
    float4 c1 = float4(1, 0.0425, 1.04, -0.04);
    float4 r = rough * c0 + c1;
    float a004 = min(r.x * r.x, exp2(-9.28 * nv)) * r.x + r.y;
    return float2(-1.04, 1.04) * a004 + r.zw;
}

struct Material
{
    float3 color;
    float metal;
    float rough;
    float coat;
    float coat_rough;
    float3 emissive;
};

float4 mark_ps(MarkOut i) : SV_Target
{
    Material m;
    if (i.material < 0.5)
    {
        m.color = hex(0x8ff59d); m.metal = 0.05; m.rough = 0.32; m.coat = 0.7; m.coat_rough = 0.18;
        m.emissive = hex(0x52e070) * 0.5;
    }
    else
    {
        m.color = hex(0x1f7f6c); m.metal = 0.55; m.rough = 0.30; m.coat = 0.5; m.coat_rough = 0.0;
        m.emissive = hex(0x0d3a33) * 0.5;
    }
    m.rough = max(m.rough, 0.0525);
    m.coat_rough = max(m.coat_rough, 0.0525);
    float3 n = normalize(i.normal);
    float3 v = normalize(float3(0, 0, 7.4) - i.world);
    float nv = saturate(dot(n, v));
    float3 diffuse = m.color * (1 - m.metal);
    float3 f0 = lerp(float3(0.04, 0.04, 0.04), m.color, m.metal);

    float3 direct_d = 0, direct_s = 0, coat_s = 0;
    float3 dirs[3] = { normalize(float3(-3, 4, 6)), normalize(float3(-5, -2, 3)), float3(0, 0, 0) };
    float3 cols[3] = { float3(1, 1, 1), hex(0x78d8d7) * 2.6, float3(0, 0, 0) };
    // The violet point light behind: 30 candela, reach 20, decay 2.
    float3 to = float3(4, 2, -3) - i.world;
    float dist = length(to);
    dirs[2] = to / dist;
    float fall = 1.0 / max(dist * dist, 0.01);
    float cut = saturate(1 - pow(dist / 20.0, 4));
    cols[2] = hex(0x6a74c9) * 30 * fall * cut * cut;
    [unroll]
    for (int k = 0; k < 3; k++)
    {
        float nl = saturate(dot(n, dirs[k]));
        float3 irr = nl * cols[k];
        direct_d += irr * diffuse / PI;
        direct_s += irr * brdf_ggx(dirs[k], v, n, f0, m.rough);
        coat_s += irr * brdf_ggx(dirs[k], v, n, float3(0.04, 0.04, 0.04), m.coat_rough);
    }
    // Ambient #183347 ×1.2.
    float3 indirect_d = hex(0x183347) * 1.2 * diffuse / PI;
    // The room: diffuse and reflected.
    float2 ab = env_brdf(m.rough, nv);
    float3 fss = f0 * ab.x + ab.y;
    float3 r = reflect(-v, n);
    indirect_d += diffuse * (1 - fss) * room(n, 1.0);
    float3 indirect_s = room(r, m.rough) * fss;
    float2 abc = env_brdf(m.coat_rough, nv);
    float3 coat_i = room(r, m.coat_rough) * (0.04 * abc.x + abc.y);

    float3 light = direct_d + indirect_d + direct_s + indirect_s + m.emissive;
    float fcc = f_schlick(float3(0.04, 0.04, 0.04), 1, nv).x;
    light = light * (1 - m.coat * fcc) + (coat_s + coat_i) * m.coat;
    return float4(srgb_from_linear(aces(light)), 1);
}
