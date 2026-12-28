#version 330 core
in vec2 v_uv;
in float v_near;
out vec4 o_color;
uniform sampler2D u_tex0;
uniform vec3 u_color;

void main() {
    vec4 t = texture(u_tex0, v_uv);
    o_color = vec4(t.rgb * u_color, t.a * v_near);
}
