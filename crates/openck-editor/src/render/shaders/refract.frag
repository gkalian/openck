#version 330 core
// The scene bent by the haze in front of it.
in vec2 v_uv;
out vec4 o_color;

uniform sampler2D u_tex0;
uniform sampler2D u_tex1; // What the haze says, 0 where there is none.

void main() {
    vec4 n = texture(u_tex1, v_uv);
    vec2 to = v_uv - 0.05 * n.z * (n.xy * 2.0 - 1.0);
    // Near the edges of the picture it goes less far.
    vec2 less = to;
    less = mix(less, (to - 0.85) * 0.78 + 0.85, vec2(greaterThan(to, vec2(0.85))));
    less = mix(less, 0.15 - (0.15 - to) * 0.78, vec2(lessThan(to, vec2(0.15))));
    to = clamp(mix(to, less, n.z), 0.0, 1.0);
    // What is not behind the haze does not come into it.
    bool behind = texture(u_tex1, to).z != 0.0;
    o_color = vec4(textureLod(u_tex0, behind ? to : v_uv, 0.0).rgb, 1.0);
}
