#version 330 core
// One axis of the bloom: what is brighter than the threshold, blurred.
in vec2 v_uv;
out vec4 o_color;

uniform sampler2D u_tex0;
uniform vec2 u_step;
// The threshold and the strength.
uniform vec2 u_bright;
uniform float u_level;
uniform int u_radius;

void main() {
    vec3 c = vec3(0.0);
    float all = 0.0;
    for (int i = -u_radius; i <= u_radius; i++) {
        float x = float(i) / (float(u_radius) * 0.5);
        float k = exp(-0.5 * x * x);
        c += max(textureLod(u_tex0, v_uv + u_step * float(i), u_level).rgb - u_bright.x, 0.0) * k;
        all += k;
    }
    o_color = vec4(c * u_bright.y / all, 1.0);
}
