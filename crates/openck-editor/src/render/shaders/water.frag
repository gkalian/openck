uniform sampler2D u_tex0; // waves, by layer
uniform sampler2D u_tex1;
uniform sampler2D u_tex2;
uniform sampler2D u_tex3; // how far what is already drawn is

uniform mat4 u_unproject;  // from the picture to the scene
uniform vec3 u_to_light;
uniform vec3 u_light;
uniform bool u_sunny;      // the light is the sun
uniform bool u_sky;        // there is a sky to reflect
uniform vec3 u_upper;
uniform vec3 u_horizon;
uniform vec3 u_shallow;
uniform vec3 u_deep;
uniform vec3 u_reflection;
uniform vec3 u_mirror;     // reflectivity, what is reflected looking straight down, how far the waves bend it
uniform vec3 u_murk;       // far, length, power
uniform vec4 u_by_depth;   // reflection, refraction, waves, specular
uniform vec4 u_sun;        // power and magnitude of the reflection, then of the sparkle
uniform vec3 u_scale;
uniform vec3 u_amplitude;
uniform vec2 u_shift[3];

// The rule is the CK's own (docs/ck/render-window.md).
void main() {
    if (all(greaterThan(v_position.xy, u_hole.xy)) && all(lessThan(v_position.xy, u_hole.zw))) discard;
    vec3 look = normalize(v_position - u_eye);

    // How much water the eye looks through, along the ray and straight down.
    float z = texelFetch(u_tex3, ivec2(gl_FragCoord.xy), 0).r;
    vec2 at = gl_FragCoord.xy / vec2(textureSize(u_tex3, 0));
    vec4 floor_ = u_unproject * vec4(vec3(at, z) * 2.0 - 1.0, 1.0);
    vec3 way = z < 1.0 ? floor_.xyz / floor_.w - v_position : vec3(1e6);
    float along = clamp(length(way) / u_murk.x, 0.0, 1.0);
    float down = clamp(abs(way.z) / u_murk.x, 0.0, 1.0);

    vec2 p = v_position.xy;
    vec3 n = vec3(0.0, 0.0, 1.0);
    if (u_amplitude.x != 0.0) n += u_amplitude.x * (texture(u_tex0, p / u_scale.x + u_shift[0]).xyz * 2.0 - vec3(1.0, 1.0, 2.0));
    if (u_amplitude.y != 0.0) n += u_amplitude.y * (texture(u_tex1, p / u_scale.y + u_shift[1]).xyz * 2.0 - 1.0);
    if (u_amplitude.z != 0.0) n += u_amplitude.z * (texture(u_tex2, p / u_scale.z + u_shift[2]).xyz * 2.0 - 1.0);
    n = dot(n, n) > 1e-8 ? normalize(n) : vec3(0.0, 0.0, 1.0);
    n = normalize(mix(vec3(0.0, 0.0, 1.0), n, mix(1.0, down, u_by_depth.z)));

    vec3 back = reflect(look, mix(vec3(0.0, 0.0, 1.0), n, u_mirror.z));
    vec3 seen = u_sky ? mix(u_horizon, u_upper, clamp(back.z, 0.0, 1.0)) : u_reflection;
    vec3 mirrored = mix(u_reflection, seen, clamp(u_mirror.x, 0.0, 1.0));
    float fresnel = mix(u_mirror.y, 1.0, pow(1.0 - clamp(dot(-look, n), 0.0, 1.0), 5.0));
    float mirror = clamp(fresnel * mix(1.0, along, u_by_depth.x), 0.0, 1.0);

    vec3 body = mix(u_shallow, u_deep, along);
    float murk = 1.0 - pow(clamp((u_murk.x - along * u_murk.x) / u_murk.y, 0.0, 1.0), u_murk.z);
    vec3 shine = vec3(0.0);
    if (u_sunny) {
        body *= clamp(dot(u_to_light, n), 0.0, 1.0);
        shine = u_light * (pow(clamp(dot(back, u_to_light), 0.0, 1.0), max(u_sun.x, 1.0)) * u_sun.y
            + pow(clamp(dot(n, vec3(-0.099, -0.099, 0.99)), 0.0, 1.0), max(u_sun.z, 1.0)) * u_sun.w) * mix(1.0, down, u_by_depth.w);
    }
    // What is behind stays by the two parts it is seen through; the colour is multiplied by its alpha already.
    float alpha = 1.0 - (1.0 - murk) * (1.0 - mirror);
    vec3 color = body * murk * (1.0 - mirror) + mirrored * mirror + shine;
    o_color = vec4(mix(color, u_fog.rgb * alpha, fog()), alpha) * u_fade;
}
