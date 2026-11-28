#version 120

uniform sampler2D colortex7;
uniform float viewWidth;
uniform float viewHeight;

// The sky the `prepare` pass painted.
void main() {
/* DRAWBUFFERS:0 */
    gl_FragData[0] = texture2D(colortex7, gl_FragCoord.xy / vec2(viewWidth, viewHeight));
}
