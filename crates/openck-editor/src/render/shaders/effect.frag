uniform sampler2D u_tex0; // source
uniform sampler2D u_tex1; // greyscale palette
uniform uint u_has;
uniform vec4 u_falloff;   // start and stop (cosines), start and stop opacity

void main() {
    if (all(greaterThan(v_position.xy, u_hole.xy)) && all(lessThan(v_position.xy, u_hole.zw))) discard;
    vec4 t = (u_has & 1u) != 0u ? texture(u_tex0, v_uv) : vec4(1.0);
    vec4 tone = vec4(u_emissive.rgb, u_alpha);
    if (has2(VERTEX_COLORS)) tone.rgb *= v_color.rgb;
    if (has1(VERTEX_ALPHA)) tone.a *= v_color.a;
    if (has1(FALLOFF) && dot(v_normal, v_normal) > 1e-8) {
        float c = abs(dot(normalize(v_normal), normalize(u_eye - v_position)));
        float span = u_falloff.y - u_falloff.x;
        float k = abs(span) > 1e-5 ? clamp((c - u_falloff.x) / span, 0.0, 1.0) : 1.0;
        tone.a *= mix(u_falloff.z, u_falloff.w, k);
    }
    vec4 c = t * tone;
    // The palette is looked up by the texture's tone and the colour's strength.
    if ((u_has & 2u) != 0u) {
        if (has1(GREY_TO_COLOR)) c.rgb = texture(u_tex1, vec2(t.g, tone.r)).rgb;
        if (has1(GREY_TO_ALPHA)) c.a = texture(u_tex1, vec2(t.a, tone.a)).a;
    }
    alpha_test(c.a);
    // The fog of what lies behind is there already.
    o_color = vec4(c.rgb * u_emissive.w, c.a * u_fade * (1.0 - fog()));
}
