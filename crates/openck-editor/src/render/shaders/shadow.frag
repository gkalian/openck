uniform sampler2D u_tex0;
uniform uint u_has;

// Only the depth is kept; what is cut out lets the light through.
void main() {
    if (all(greaterThan(v_position.xy, u_hole.xy)) && all(lessThan(v_position.xy, u_hole.zw))) discard;
    if (u_test != 0 && (u_has & 1u) != 0u) alpha_test(texture(u_tex0, v_uv).a * u_alpha);
    o_color = vec4(1.0);
}
