
// Haze: not a colour but where the picture behind goes and how far (docs/ck/preview-window.md).
uniform sampler2D u_tex0;
uniform sampler2D u_tex1;
uniform mat4 u_view;
uniform float u_haze;

const uint CLAMPED = 0x2000u;
const uint FIRE = 0x10000u;

void main() {
    if (u_test != 0) alpha_test(texture(u_tex0, v_uv).a);
    vec2 n = texture(u_tex1, v_uv).xy - 0.5;
    n = has1(CLAMPED) ? clamp(n * 2.0, -0.1, 0.1) * 0.9 : n * 1.8;
    n += (mat3(u_view) * v_normal).xy;
    // Weaker from far away.
    n /= max(1.0 / gl_FragCoord.w * 0.001333 + 0.8, 1.0);
    float k = u_haze * u_fade;
    if (has2(VERTEX_COLORS)) k *= v_color.a;
    // Fire: weaker to the edges, where the surface turns away.
    if (has1(FIRE)) k *= dot(normalize(v_normal), normalize(u_eye - v_position));
    o_color = vec4(n * 0.5 + 0.5, k, 1.0);
}
