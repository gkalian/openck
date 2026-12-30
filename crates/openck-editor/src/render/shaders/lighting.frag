uniform sampler2D u_tex0;   // diffuse
uniform sampler2D u_tex1;   // normal, specular in alpha
uniform sampler2D u_tex2;   // glow
uniform sampler2D u_tex3;   // detail of a face
uniform samplerCube u_tex4; // environment
uniform sampler2D u_tex5;   // environment mask
uniform sampler2D u_tex6;   // colour mask of a face
uniform sampler2D u_tex7;   // specular of model space normals

in float v_shade;

uniform uint u_has;          // which textures there are, by slot
uniform bool u_two_channels; // the normal map has no Z and no specular (BC5)
uniform mat4 u_world;
uniform vec4 u_specular;
uniform float u_glossiness;
uniform float u_env_scale;
uniform vec3 u_tint;
uniform vec3 u_to_light;
uniform vec3 u_light;
uniform vec3 u_ambient;
uniform vec3 u_ambient_slope[3];
uniform int u_tone;          // 0 tint, 1 skin, 2 face
uniform bool u_land;
uniform int u_lamps;
uniform vec4 u_lamp[8]; // position, radius
uniform vec3 u_lamp_color[8];
uniform sampler2DShadow u_shade; // from the sun
uniform mat4 u_shade_at;
uniform bool u_shaded;

// How much of the sun reaches the point: 1 beyond the picture of the shadows.
float sunlit(vec3 n) {
    if (!u_shaded) return 1.0;
    // Off the surface by its slope, so that it does not shade itself.
    float texel = 2.0 / (length(vec3(u_shade_at[0][0], u_shade_at[1][0], u_shade_at[2][0])) * float(textureSize(u_shade, 0).x));
    vec3 p = (u_shade_at * vec4(v_position + n * texel * 1.5, 1.0)).xyz;
    vec2 edge = smoothstep(0.9, 1.0, abs(p.xy));
    p = p * 0.5 + 0.5;
    if (p.z >= 1.0) return 1.0;
    float lit = 0.0;
    for (int i = 0; i < 4; i++)
        lit += texture(u_shade, vec3(p.xy + (vec2(i & 1, i >> 1) - 0.5) / vec2(textureSize(u_shade, 0)), p.z));
    return mix(lit * 0.25, 1.0, max(edge.x, edge.y));
}

// Skin under a colour: half grey leaves it as it is.
vec3 toned(vec3 skin, vec3 tone) { return skin * skin + 2.0 * tone * skin * (1.0 - skin); }

bool has(int slot) { return (u_has & (1u << uint(slot))) != 0u; }

void main() {
    if (all(greaterThan(v_position.xy, u_hole.xy)) && all(lessThan(v_position.xy, u_hole.zw))) discard;
    vec4 base = texture(u_tex0, v_uv);
    float alpha = base.a * u_alpha;
    // On trees the alpha of a vertex is how the wind moves it.
    if (has1(VERTEX_ALPHA) && !has2(TREE_ANIM)) alpha *= v_color.a;
    if (u_land) alpha = v_color.a;
    // Small mips average needles and leaves away: without this far trees are bare.
    vec2 size = vec2(textureSize(u_tex0, 0));
    vec2 dx = dFdx(v_uv) * size, dy = dFdy(v_uv) * size;
    float mip = max(0.5 * log2(max(dot(dx, dx), dot(dy, dy))), 0.0);
    alpha_test(alpha * (1.0 + 0.25 * mip));

    vec3 n;
    float mask = 1.0;
    if (has1(MODEL_NORMALS) && has(1)) {
        // Model space normals: the texture holds X, Z, Y (checked on the vanilla body).
        n = mat3(u_world) * (texture(u_tex1, v_uv).rbg * 2.0 - 1.0);
        mask = has(7) ? texture(u_tex7, v_uv).r : 0.0;
    } else {
        vec4 t = texture(u_tex1, v_uv);
        vec3 m = t.xyz * 2.0 - 1.0;
        if (u_two_channels) m.z = sqrt(max(0.0, 1.0 - dot(m.xy, m.xy)));
        else mask = t.a;
        n = v_normal * m.z;
        if (dot(v_along_u, v_along_u) > 1e-8) n += normalize(v_along_u) * length(v_normal) * m.x;
        if (dot(v_along_v, v_along_v) > 1e-8) n += normalize(v_along_v) * length(v_normal) * m.y;
        if (!gl_FrontFacing) n = -n;
    }
    vec3 to_eye = normalize(u_eye - v_position);
    // A mesh without normals (or with zero ones) is lit as if it faced the camera.
    n = dot(n, n) > 1e-8 ? normalize(n) : to_eye;

    vec3 albedo = base.rgb;
    if (u_tone == 2) {
        if (has(6)) albedo = toned(albedo, texture(u_tex6, v_uv).rgb);
        // A quarter is neutral here.
        if (has(3)) albedo *= texture(u_tex3, v_uv).rgb * 4.0;
    } else {
        albedo = u_tone == 1 ? toned(albedo, u_tint) : albedo * u_tint;
    }
    if (has2(VERTEX_COLORS)) albedo *= v_color.rgb;

    albedo *= v_shade;

    float facing = max(dot(n, u_to_light), 0.0);
    float sun = facing > 0.0 ? sunlit(n) : 1.0;
    vec3 ambient = max(u_ambient + u_ambient_slope[0] * n.x + u_ambient_slope[1] * n.y + u_ambient_slope[2] * n.z, 0.0);
    vec3 light = ambient + u_light * (facing * sun);
    for (int i = 0; i < u_lamps; i++) {
        vec3 to = u_lamp[i].xyz - v_position;
        float d = length(to) / u_lamp[i].w;
        light += u_lamp_color[i] * (max(dot(n, normalize(to)), 0.0) * max(1.0 - d * d, 0.0));
    }
    if (has1(OWN_EMIT) || has2(GLOW_MAP)) {
        vec3 glow = u_emissive.rgb * u_emissive.w;
        if (has2(GLOW_MAP) && has(2)) glow *= texture(u_tex2, v_uv).rgb;
        light += glow;
    }
    vec3 color = albedo * light;

    if (has(4) && u_env_scale > 0.0) {
        float m = has(5) ? texture(u_tex5, v_uv).r : mask;
        color += texture(u_tex4, reflect(-to_eye, n)).rgb * (m * u_env_scale) * (u_ambient + u_light * 0.5);
    }
    if (has1(SPECULAR)) {
        float s = pow(max(dot(n, normalize(u_to_light + to_eye)), 0.0), max(u_glossiness, 1.0));
        color += u_specular.rgb * (u_specular.w * s * mask * sun) * u_light;
    }
    o_color = vec4(fogged(color, 1.0), alpha * u_fade);
}
