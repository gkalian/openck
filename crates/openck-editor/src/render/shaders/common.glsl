#version 330 core
in vec3 v_position;
in vec2 v_uv;
in vec3 v_normal;
in vec3 v_along_u;
in vec3 v_along_v;
in vec4 v_color;

out vec4 o_color;

uniform vec3 u_eye;
uniform uint u_flags1;
uniform uint u_flags2;
uniform float u_alpha;
uniform vec4 u_emissive;
uniform int u_test; // NiAlphaProperty function, 0 (always) without a test
uniform float u_threshold;
uniform float u_fade;
uniform vec4 u_hole;      // a rectangle of the world where a distant model is not drawn: west, south, east, north
uniform vec4 u_fog;       // colour, the most it covers
uniform vec3 u_fog_far;   // the colour it goes over to as it thickens
uniform vec3 u_fog_range; // near, far, power; no fog when far is not beyond near

// The first word of shader flags.
const uint SPECULAR = 0x1u;
const uint VERTEX_ALPHA = 0x8u;
const uint GREY_TO_COLOR = 0x10u;
const uint GREY_TO_ALPHA = 0x20u;
const uint FALLOFF = 0x40u;
const uint MODEL_NORMALS = 0x1000u;
const uint OWN_EMIT = 0x400000u;
// The second word.
const uint VERTEX_COLORS = 0x20u;
const uint GLOW_MAP = 0x40u;
const uint TREE_ANIM = 0x20000000u;

bool has1(uint bit) { return (u_flags1 & bit) != 0u; }
bool has2(uint bit) { return (u_flags2 & bit) != 0u; }

float fog() {
    float span = u_fog_range.y - u_fog_range.x;
    if (span <= 0.0) return 0.0;
    float k = clamp((distance(u_eye, v_position) - u_fog_range.x) / span, 0.0, 1.0);
    return min(pow(k, u_fog_range.z), u_fog.w);
}

vec3 fogged(vec3 color, float alpha) {
    float k = fog();
    return mix(color, mix(u_fog.rgb, u_fog_far, k) * alpha, k);
}

void alpha_test(float a) {
    bool pass = true;
    if (u_test == 1) pass = a < u_threshold;
    else if (u_test == 2) pass = a == u_threshold;
    else if (u_test == 3) pass = a <= u_threshold;
    else if (u_test == 4) pass = a > u_threshold;
    else if (u_test == 5) pass = a != u_threshold;
    else if (u_test == 6) pass = a >= u_threshold;
    else if (u_test == 7) pass = false;
    if (!pass) discard;
}
