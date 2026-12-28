#version 330 core
layout(location = 0) in vec3 a_position;
layout(location = 1) in vec2 a_uv;
layout(location = 2) in vec3 a_normal;
layout(location = 3) in vec3 a_along_u;
layout(location = 4) in vec3 a_along_v;
layout(location = 5) in vec4 a_color;

// A tuft of a crowd: the axes of its place with the place itself, then the shade.
layout(location = 6) in mat4 a_place;

uniform bool u_crowd;
uniform mat4 u_view_projection;
uniform mat4 u_world;
uniform vec3 u_corner; // of a crowd
uniform vec4 u_uv; // offset, scale

out vec3 v_position;
out vec2 v_uv;
out vec3 v_normal;
out vec3 v_along_u;
out vec3 v_along_v;
out vec4 v_color;
out float v_shade;

void main() {
    mat4 world = u_world;
    v_shade = 1.0;
    if (u_crowd) {
        mat4 place = a_place;
        v_shade = place[0].w;
        place[0].w = 0.0;
        world = place * u_world;
        // The place is in the cell, the cell in the scene.
        world[3].xyz += u_corner;
    }
    vec4 p = world * vec4(a_position, 1.0);
    mat3 r = mat3(world); // the scale is uniform, the fragment shader normalizes
    v_position = p.xyz;
    v_uv = a_uv * u_uv.zw + u_uv.xy;
    v_normal = r * a_normal;
    v_along_u = r * a_along_u;
    v_along_v = r * a_along_v;
    v_color = a_color;
    gl_Position = u_view_projection * p;
}
