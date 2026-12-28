#version 330 core
layout(location = 0) in vec3 a_position;
layout(location = 1) in vec2 a_uv;
layout(location = 5) in vec4 a_color;

uniform mat4 u_view_projection; // of a camera that stands at the origin
uniform mat4 u_world;
uniform vec4 u_uv; // offset, scale

out vec2 v_uv;
out vec4 v_color;

void main() {
    v_uv = a_uv * u_uv.zw + u_uv.xy;
    v_color = a_color;
    // Beyond everything, whatever the far plane is.
    gl_Position = (u_view_projection * u_world * vec4(a_position, 1.0)).xyww;
}
