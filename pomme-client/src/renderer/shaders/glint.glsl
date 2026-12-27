// `TextureTransform.setupGlintTexturing`: the scaled coordinates, turned by
// 10 degrees and scrolled.
vec2 glint_uv(vec2 uv, vec2 scroll) {
    const vec2 TURN = vec2(0.98480775, 0.17364818);
    return vec2(TURN.x * uv.x - TURN.y * uv.y, TURN.y * uv.x + TURN.x * uv.y) + scroll;
}
