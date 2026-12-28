#version 330 core
in vec2 v_uv;
in vec4 v_color;
out vec4 o_color;

uniform sampler2D u_tex0;
uniform int u_mode; // 0 the dome, 1 a texture under a colour, 2 the same with the alpha of the vertices
uniform vec3 u_upper;
uniform vec3 u_lower;
uniform vec3 u_horizon;
uniform vec4 u_color;

void main() {
    if (u_mode == 0) {
        // The dome of the game keeps in its vertices how much of each colour there is.
        o_color = vec4(u_horizon * v_color.r + u_lower * v_color.g + u_upper * v_color.b, v_color.a);
        return;
    }
    vec4 c = texture(u_tex0, v_uv) * u_color;
    if (u_mode == 2) c.a *= v_color.a;
    o_color = c;
}
