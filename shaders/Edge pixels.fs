/*{
    "DESCRIPTION": "Edge pixels: the picture's strongest edges as chunky solid blocks, like a low-resolution edge detector on an old monitor. Contrast decides how many edges survive.",
    "CREDIT": "KOVVBOJ (original; look inspired by Ladybug's Edge Detection)",
    "ISFVSN": "2",
    "CATEGORIES": [ "Stylize" ],
    "INPUTS": [
        { "NAME": "inputImage", "TYPE": "image" },

        { "NAME": "blockSize", "LABEL": "Block size", "TYPE": "float", "DEFAULT": 7.0, "MIN": 1.0, "MAX": 40.0 },
        { "NAME": "threshold", "LABEL": "Threshold", "TYPE": "float", "DEFAULT": 0.8, "MIN": 0.01, "MAX": 2.0 },
        { "NAME": "contrast", "LABEL": "Contrast", "TYPE": "float", "DEFAULT": 2.5, "MIN": 0.25, "MAX": 8.0 },

        { "NAME": "ink", "LABEL": "Ink", "TYPE": "color", "DEFAULT": [ 0.275, 1.0, 0.235, 1.0 ] },
        { "NAME": "background", "LABEL": "Background", "TYPE": "color", "DEFAULT": [ 0.012, 0.02, 0.008, 1.0 ] },
        { "NAME": "invert", "LABEL": "Invert", "TYPE": "bool", "DEFAULT": false }
    ]
}*/

// Each block reads a Sobel gradient at its centre, one block apart, on luma
// pushed through a contrast curve around mid-grey. High contrast flattens
// soft gradients (a face, a sky) to black or white, so only hard edges are
// left to cross the threshold.
//
// Sizes are pixels at 1080p and scale with the output.

const vec3 LUMA = vec3(0.2126, 0.7152, 0.0722);

float tone(vec2 px) {
    float y = dot(IMG_NORM_PIXEL(inputImage, clamp(px / RENDERSIZE, 0.0, 1.0)).rgb, LUMA);
    return clamp((y - 0.5) * contrast + 0.5, 0.0, 1.0);
}

void main() {
    vec2 px = isf_FragNormCoord * RENDERSIZE;
    float b = blockSize * RENDERSIZE.y / 1080.0;
    vec2 c = (floor(px / b) + 0.5) * b;

    float tl = tone(c + vec2(-b, b)), t = tone(c + vec2(0.0, b)), tr = tone(c + vec2(b, b));
    float l = tone(c + vec2(-b, 0.0)), r = tone(c + vec2(b, 0.0));
    float bl = tone(c + vec2(-b, -b)), bo = tone(c + vec2(0.0, -b)), br = tone(c + vec2(b, -b));
    float gx = (tr + 2.0 * r + br) - (tl + 2.0 * l + bl);
    float gy = (tl + 2.0 * t + tr) - (bl + 2.0 * bo + br);
    bool edge = length(vec2(gx, gy)) > threshold * 2.0;

    gl_FragColor = vec4(edge != invert ? ink.rgb : background.rgb, 1.0);
}
