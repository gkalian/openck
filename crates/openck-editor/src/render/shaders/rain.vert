#version 330 core
uniform mat4 u_view_projection;
uniform vec3 u_eye;
uniform float u_time;
uniform vec3 u_velocity; // units a second
uniform vec2 u_size;     // half a particle
uniform float u_box;     // they fill a cube of this size round the eye
uniform vec2 u_offset;   // the least and the most a corner is shifted along the particle
uniform vec2 u_spin;     // the range of the turn at the beginning, turns a second: radians
uniform ivec2 u_tiles;   // pictures in the texture
uniform bool u_snow;

out vec2 v_uv;
out float v_near;

vec3 chance(uint n) {
    uvec3 v = uvec3(n, n + 7919u, n + 104729u) * 1664525u + 1013904223u;
    v.x += v.y * v.z; v.y += v.z * v.x; v.z += v.x * v.y;
    v ^= v >> 16u;
    v.x += v.y * v.z; v.y += v.z * v.x; v.z += v.x * v.y;
    return vec3(v >> 8u) / 16777216.0;
}

void main() {
    uint id = uint(gl_VertexID / 6);
    vec2 c = vec2[6](vec2(-1, -1), vec2(1, -1), vec2(1, 1), vec2(-1, -1), vec2(1, 1), vec2(-1, 1))[gl_VertexID % 6];
    vec3 r = chance(id), q = chance(id + 500000u);
    // Whoever leaves the cube on one side comes in on the other.
    vec3 p = mod(r * u_box + u_velocity * u_time - u_eye, u_box) - u_box * 0.5;
    v_near = 1.0 - smoothstep(0.35, 0.5, length(p) / u_box);
    vec3 look = normalize(p);
    vec3 up = u_snow ? vec3(0.0, 0.0, 1.0) : normalize(-u_velocity);
    vec3 side = cross(look, up);
    side = dot(side, side) > 1e-6 ? normalize(side) : vec3(1.0, 0.0, 0.0);
    if (u_snow) up = cross(side, look);
    float turn = (q.x * 2.0 - 1.0) * u_spin.x + (u_snow ? u_spin.y * u_time : 0.0);
    vec2 k = mat2(cos(turn), sin(turn), -sin(turn), cos(turn)) * (c * u_size);
    p += side * k.x + up * (k.y + mix(u_offset.x, u_offset.y, q.y));
    ivec2 tile = ivec2(int(q.z * 65536.0) % u_tiles.x, int(q.y * 65536.0) % u_tiles.y);
    v_uv = (vec2(tile) + vec2(c.x, -c.y) * 0.5 + 0.5) / vec2(u_tiles);
    gl_Position = u_view_projection * vec4(p + u_eye, 1.0);
}
