#version 330 core
// An image space and its modifier over the scene (docs/ck/image-space.md).
in vec2 v_uv;
out vec4 o_color;

uniform sampler2D u_tex0;
uniform sampler2D u_tex1; // What shines, blurred.
uniform sampler2D u_tex2; // The depth.
uniform vec2 u_texel;
// Saturation, brightness, contrast.
uniform vec3 u_cinematic;
uniform vec4 u_tint;
uniform vec4 u_fade;
// The radius of the blur in pixels of a quarter of the picture, the strength of the radial blur.
uniform vec2 u_blur;
// How far the two pictures of double vision are from the middle.
uniform vec2 u_double;
uniform vec2 u_center;
// Where the radial blur starts, ramps up, starts to go down and ramps down.
uniform vec4 u_ramp;
uniform bool u_hdr;
// How bright a place may be to take the bloom, the brightness shown as white.
uniform vec2 u_film;
// The strength of what is out of focus, the distance in focus, how far from it the blur is full, its radius.
uniform vec4 u_focus;
// What is out of focus: nearer, farther, the sky.
uniform vec3 u_sides;
uniform vec2 u_unproject;
// The mean brightness the eye is used to, and how much brighter the picture seems until it is used to this one.
uniform vec2 u_eye;

const vec3 EYE = vec3(0.2125, 0.7154, 0.0721);

vec3 texel(vec2 uv) {
    return textureLod(u_tex0, uv, 0.0).rgb;
}

float unfocused(vec2 uv) {
    if (u_focus.x <= 0.0) return 0.0;
    float d = texture(u_tex2, uv).r;
    if (d >= 1.0) return u_sides.y * u_sides.z * u_focus.x;
    float far = u_unproject.y / (d * 2.0 - 1.0 + u_unproject.x);
    float side = far < u_focus.y ? u_sides.x : u_sides.y;
    return side * u_focus.x * clamp(abs(far - u_focus.y) / u_focus.z, 0.0, 1.0);
}

// A bell curve as wide as half the radius and cut at the radius, over a quarter of the picture.
vec3 blurred(vec2 uv, float radius) {
    float r = min(radius, 7.0) * 4.0;
    vec3 c = vec3(0.0);
    for (int i = 0; i < 32; i++) {
        float a = float(i) * 2.399963;
        float far = 0.5 * sqrt(-2.0 * log(1.0 - 0.864665 * (float(i) + 0.5) / 32.0));
        c += textureLod(u_tex0, uv + vec2(cos(a), sin(a)) * far * r * u_texel, 2.0).rgb;
    }
    return c / 32.0;
}

vec3 picture(vec2 uv) {
    vec3 c = texel(uv);
    float out_of = clamp(unfocused(uv), 0.0, 1.0);
    if (out_of > 0.0) c = mix(c, blurred(uv, u_focus.w), out_of);
    if (u_blur.x > 0.0) c = mix(c, blurred(uv, u_blur.x), min(u_blur.x, 1.0));
    return c;
}

float radial(float d) {
    float up = u_ramp.y > 0.0 ? clamp((d - u_ramp.x) / u_ramp.y, 0.0, 1.0) : step(u_ramp.x, d);
    float down = u_ramp.w > 0.0 ? clamp((d - u_ramp.z) / u_ramp.w, 0.0, 1.0) : 0.0;
    return u_blur.y * up * (1.0 - down);
}

vec3 seen(vec2 uv) {
    vec2 way = u_center - uv;
    float k = radial(length(way));
    if (k == 0.0) return picture(uv);
    vec3 c = vec3(0.0);
    for (int i = 0; i < 8; i++) c += picture(uv + way * k * float(i) / 8.0);
    return c / 8.0;
}

void main() {
    vec3 c = u_double == vec2(0.0) ? seen(v_uv) : 0.5 * (seen(clamp(v_uv + u_double, 0.0, 1.0)) + seen(clamp(v_uv - u_double, 0.0, 1.0)));
    // The middle of the contrast: the mean brightness; without an image space by eye.
    float middle = 0.2;
    if (u_hdr) {
        middle = u_eye.x;
        float was = max(dot(c, EYE), 0.00001);
        float bright = was * u_eye.y;
        float now = bright * (bright * u_film.y + 1.0) / (bright + 1.0);
        c = c * (now / was) + texture(u_tex1, v_uv).rgb * clamp(u_film.x - now, 0.0, 1.0);
    }
    float light = dot(c, EYE);
    c = mix(vec3(light), c, u_cinematic.x);
    c = mix(c, light * u_tint.rgb, u_tint.a);
    c = mix(vec3(middle), c * u_cinematic.y, u_cinematic.z);
    c = mix(c, u_fade.rgb, u_fade.a);
    o_color = vec4(clamp(c, 0.0, 1.0), 1.0);
}
