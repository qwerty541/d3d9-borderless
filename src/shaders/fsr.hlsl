// The shaders of fsr.rs: FidelityFX Super Resolution 1 by AMD, written anew for Direct3D 9.
//
// After a change here, scripts/compile_shaders.py makes the compiled files next to this one.
//
// The algorithm and the numbers are those of ffx_fsr1.h, version 1.0.2, which is
// Copyright (c) 2021 Advanced Micro Devices, Inc. Its license is in LICENSE-FSR, next to this file.
//
// What is different from the original:
// - It was made for graphics cards that can do more than those of Direct3D 9, so it reads the pixels one
//   by one, and not four at a time.
// - Instead, it does four calculations of the same kind at once, where the original has a function that is
//   called four times or twelve times.
// - It divides where the original has a rougher but faster way for that, which needs integers.

// The picture that is read, pixel by pixel. Beyond its edges there is the last pixel again.
sampler2D picture : register(s0);

// How large one of its pixels is, if the whole picture is 1x1. Then, for `enlarge`, how many pixels of the
// game there are for one of the monitor, and for `sharpen`, where the picture begins on the monitor.
float4 given : register(c0);

// Anything smaller than this is as good as nothing
static const float TINY = 1.0 / 32768.0;

float3 at(float2 pixel)
{
    return tex2D(picture, (pixel + 0.5) * given.xy).rgb;
}

// How bright a color is, times two
float luma(float3 color)
{
    return dot(color, float3(0.5, 1.0, 0.5));
}

// The corners of the rectangle that is drawn come as they are
float4 corner(float4 position : POSITION) : POSITION
{
    return position;
}

// EASU, edge adaptive spatial upsampling: finds out how the edges run at this point, and mixes the pixels
// around it along the edge instead of across.
float4 enlarge(float2 pixel : VPOS) : COLOR
{
    // `f` is the pixel of the game up and to the left of this point
    float2 exact = (pixel + 0.5) * given.zw - 0.5;
    float2 first = floor(exact);
    float2 part = exact - first;

    //    b c
    //  e f g h
    //  i j k l
    //    n o
    float3 b = at(first + float2(0, -1)), c = at(first + float2(1, -1));
    float3 e = at(first + float2(-1, 0)), f = at(first);
    float3 g = at(first + float2(1, 0)), h = at(first + float2(2, 0));
    float3 i = at(first + float2(-1, 1)), j = at(first + float2(0, 1));
    float3 k = at(first + float2(1, 1)), l = at(first + float2(2, 1));
    float3 n = at(first + float2(0, 2)), o = at(first + float2(1, 2));

    // The four pixels in the middle, each with its neighbors, and how close each of them is
    float4 middle = float4(luma(f), luma(g), luma(j), luma(k));
    float4 above = float4(luma(b), luma(c), middle.xy);
    float4 below = float4(middle.zw, luma(n), luma(o));
    float4 left = float4(luma(e), middle.x, luma(i), middle.z);
    float4 right = float4(middle.y, luma(h), middle.w, luma(l));
    float4 share = float4(1 - part.x, part.x, 1 - part.x, part.x)
        * float4(1 - part.y, 1 - part.y, part.y, part.y);

    // Where the picture gets brighter, and whether that is an even slope (1) or just a thin line (0)
    float4 across = right - left;
    float4 down = below - above;
    float4 steepest_across = max(abs(right - middle), abs(middle - left));
    float4 steepest_down = max(abs(below - middle), abs(middle - above));
    float4 even_across = saturate(abs(across) / max(steepest_across, TINY));
    float4 even_down = saturate(abs(down) / max(steepest_down, TINY));
    float2 direction = float2(dot(across, share), dot(down, share));
    float edge = dot(even_across * even_across + even_down * even_down, share) / 2;
    edge *= edge;
    float square = dot(direction, direction);
    direction = square < TINY ? float2(1, 0) : direction * rsqrt(max(square, TINY));

    // The more of an edge this is, the longer and thinner is the area that the color comes from
    float stretch = 1 / max(abs(direction.x), abs(direction.y));
    float2 shape = float2(1 + (stretch - 1) * edge, 1 - 0.5 * edge);
    float lobe = 0.5 + (0.25 - 0.04 - 0.5) * edge;
    float end = 1 / lobe;

    float3 sum = 0;
    float weight = 0;
    // Four pixels at once: their places from `f`, and their colors
    #define ADD(X, Y, A, B, C, D) \
    { \
        float4 x = X - part.x; \
        float4 y = Y - part.y; \
        float4 along_x = (x * direction.x + y * direction.y) * shape.x; \
        float4 along_y = (y * direction.x - x * direction.y) * shape.y; \
        float4 distance = min(along_x * along_x + along_y * along_y, end); \
        float4 base = 2.0 / 5.0 * distance - 1; \
        float4 window = lobe * distance - 1; \
        float4 w = (25.0 / 16.0 * base * base - 9.0 / 16.0) * window * window; \
        sum += A * w.x + B * w.y + C * w.z + D * w.w; \
        weight += dot(w, 1); \
    }
    ADD(float4(0, 1, -1, 0), float4(-1, -1, 1, 1), b, c, i, j)
    ADD(float4(0, -1, 1, 2), float4(0, 0, 1, 1), f, e, k, l)
    ADD(float4(2, 1, 1, 0), float4(0, 0, 2, 2), h, g, o, n)

    // Nothing gets brighter or darker than the closest pixels are, or there would be rings around edges
    float3 darkest = min(min(f, g), min(j, k));
    float3 brightest = max(max(f, g), max(j, k));
    return float4(clamp(sum / weight, darkest, brightest), 1);
}

// RCAS, robust contrast adaptive sharpening: as sharp as it can be without getting darker than black or
// brighter than white.
float4 sharpen(float2 pixel : VPOS) : COLOR
{
    // Nothing would be 0, and each step cuts the sharpness in half. This is what AMD recommends.
    static const float SHARPNESS = exp2(-0.2);
    static const float LIMIT = 0.25 - 1.0 / 16.0;

    //    b
    //  d e f
    //    h
    float2 here = pixel - given.zw;
    float3 b = at(here + float2(0, -1)), d = at(here + float2(-1, 0));
    float3 e = at(here);
    float3 f = at(here + float2(1, 0)), h = at(here + float2(0, 1));
    float3 darkest = min(min(b, d), min(f, h));
    float3 brightest = max(max(b, d), max(f, h));
    float3 until_black = min(darkest, e) / max(4 * brightest, TINY);
    float3 until_white = (1 - max(brightest, e)) / min(4 * darkest - 4, -TINY);
    float3 lobes = max(-until_black, until_white);
    float lobe = clamp(max(lobes.r, max(lobes.g, lobes.b)), -LIMIT, 0) * SHARPNESS;
    return float4((lobe * (b + d + f + h) + e) / (4 * lobe + 1), 1);
}
