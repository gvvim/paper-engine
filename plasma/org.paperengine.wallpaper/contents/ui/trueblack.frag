#version 440
// Turns colors at or below the threshold black and eases back to the original color by
// twice the threshold, so there is no visible edge. Judged by the brightest channel, which
// keeps dark but saturated colors.
layout(location = 0) in vec2 qt_TexCoord0;
layout(location = 0) out vec4 fragColor;
layout(std140, binding = 0) uniform buf {
    mat4 qt_Matrix;
    float qt_Opacity;
    float threshold;
};
layout(binding = 1) uniform sampler2D source;

void main() {
    vec4 c = texture(source, qt_TexCoord0);
    float peak = max(c.r, max(c.g, c.b));
    fragColor = c * vec4(vec3(smoothstep(threshold, threshold * 2.0, peak)), 1.0) * qt_Opacity;
}
