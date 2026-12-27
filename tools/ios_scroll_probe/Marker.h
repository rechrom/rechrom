#pragma once
#include <math.h>
#include <stddef.h>
#include <stdint.h>
#include <stdlib.h>

// BrowserLayout::MOBILE_TOP reserves 44 + 2*4 DIP for the measurement strip.
enum { Toolbar = 52, Row = 80 };
static int rowIndex(const uint8_t *pixel) {
    int r = pixel[2] - 32, g = pixel[1] - 60;
    if (pixel[0] != 193 || pixel[3] != 255 || r < 0 || r > 186 || g < 0 ||
        g > 132 || r % 6 || g % 12) return -1;
    return r / 6 + 32 * (g / 12);
}

static inline double decode(const uint8_t *bgra, size_t width, size_t height, size_t stride,
                     double scale) {
    // Cross a complete adjacent-row boundary. Uniform pages, browser UI,
    // gaps and empty elastic margins are never interpreted as zero scroll.
    if (!bgra || !isfinite(scale) || scale < 1 || width <= 24 * scale ||
        width > stride / 4 || height > SIZE_MAX / stride) return NAN;
    size_t x = width - lround(24 * scale), top = lround(Toolbar * scale);
    int previous = -1;
    size_t run = 0;
    double offset = NAN;
    for (size_t y = top; y < height; ++y) {
        int current = rowIndex(bgra + y * stride + x * 4);
        if (current != previous) {
            if (previous >= 0 && current == previous + 1 && run >= 3) {
                double candidate = current * Row - (y - top) / scale;
                // A second boundary checks marker pitch and page scale.
                if (isfinite(offset)) return fabs(offset - candidate) <= 1 / scale ? offset : NAN;
                offset = candidate;
            }
            previous = current;
            run = 0;
        }
        ++run;
    }
    return offset;
}

// Independent probes. Never infer movement from an internal scroll offset.
// At zero, the bottom-relative 4pt stamp verifies the complete flow height.
static inline double layoutHeight(const uint8_t *bgra, size_t stride, size_t height,
                                  double scale, double expected) {
    size_t top = lround(Toolbar * scale), x = lround(8 * scale);
    size_t start = 0, count = 0;
    for (size_t y = top; y < height && y < top + 64 * scale; ++y) {
        const uint8_t *p = bgra + y * stride + x * 4;
        if (p[0] == 107 && p[1] == 71 && p[2] == 229 && p[3] == 255) {
            if (!count) start = y;
            ++count;
        } else if (count) break;
    }
    if (!count || count > lround(4 * scale)) return NAN;
    return expected + ((double)start - top + count - lround(4 * scale)) / scale;
}

typedef struct {
    double offset, blank, contrast;
} Quality;

// Pink marks belong to the page sections, independently of the outer ruler.
// A sparse luma grid is a diagnostic signal only. White art can be intentional.
static inline Quality inspectContent(const uint8_t *bgra, size_t width, size_t height,
                                     size_t stride, double scale, double offset) {
    size_t top = lround(Toolbar * scale), x = width / 2 + lround(4 * scale);
    double anchor = NAN, white = 0, contrast = 0;
    size_t count = 0;
    int previous = -1;
    for (size_t y=top; y<height; ++y) {
        const uint8_t *p = bgra + y * stride + x * 4;
        int g = p[1] - 44;
        int index = p[0]==125 && p[2]==241 && p[3]==255 && g>=0 && g<192 && !(g%3) ? g/3 : -1;
        if (index>=0 && previous<0 && y>top) {
            double candidate = index*Row - (y-top)/scale;
            anchor = candidate + round((offset-candidate)/(64*Row)) * (64*Row);
            break;
        }
        previous = index;
    }
    size_t step = lround(8 * scale);
    for (size_t y=top; y<height; y+=step) {
        for (size_t u=x+step; u+34*scale<width; u+=step) {
            const uint8_t *p = bgra + y*stride + u*4;
            white += p[0]>250 && p[1]>250 && p[2]>250;
            contrast += fabs((double)(p[0]+2*p[1]+p[2]) - (p[4]+2*p[5]+p[6])) / 1020.;
            ++count;
        }
    }
    return (Quality){anchor, count ? white/count : NAN, count ? contrast/count : NAN};
}

// A second independent measurement on illustrated pages. Look for the
// actual top edge of a local PNG, including when a composited image lags
// behind the scrolling parent. The manifest supplies geometry and sky RGB.
enum { SectionHeight = 4 * Row };
typedef struct {
    int origin, height, sky;
    uint8_t text[SectionHeight];
} Section;

typedef struct {
    double imageOffset, textContrast, imageContrast;
    unsigned expected, found;
} Detail;

static inline Detail inspectImages(const uint8_t *bgra, size_t width, size_t height,
        size_t stride, double scale, double offset, const Section *sections, int rows) {
    Detail out = {NAN, NAN, NAN, 0, 0};
    size_t top = lround(Toolbar * scale);
    if (!isfinite(offset) || width < 180*scale || height <= top) return out;
    size_t center = 3*width/4;
    // Prefer the worst visible mismatch. Ignore partial edges at the
    // viewport limits. A missing photo cannot count as a matching one.
    int first = (int)floor(fmax(0, offset-48) / SectionHeight);
    for (int n=first; n*4<rows; ++n) {
        const Section *section = &sections[n];
        int y = n*SectionHeight + section->origin;
        double predicted = top + (y-offset)*scale;
        if (predicted < top+1 || y >= rows*Row || !section->height) continue;
        if (predicted+3 >= height) break;
        out.expected++;
        int sky = section->sky;
        size_t begin = (size_t)fmax(top, floor(predicted-48*scale));
        size_t end = (size_t)fmin(height, ceil(predicted+48*scale));
        int run = 0;
        for (size_t i=begin; i<end; ++i) {
            const uint8_t *p = bgra + i*stride + center*4;
            // The heavy page darkens the top of the sky with a gradient.
            if (abs(p[0]-(sky&255))>6 || abs(p[1]-((sky>>8)&255))>6 ||
                abs(p[2]-(sky>>16))>6 || p[3]!=255) { run=0; continue; }
            if (++run != 2 || i==begin+1) continue;
            double observed = y - (i-1-top)/scale;
            if (!isfinite(out.imageOffset) || fabs(observed-offset)>fabs(out.imageOffset-offset))
                out.imageOffset = observed;
            ++out.found;
            break;
        }
    }
    // Sparse local edge energy in the actual image and text bands. Keep
    // separate denominators so a missing band is never reported as sharp.
    double energy[2] = {0};
    size_t count[2] = {0};
    size_t step = lround(4*scale);
    for (size_t y=top; y<height; y+=step) {
        int doc = (int)floor(offset+(y-top)/scale);
        if (doc<0 || doc>=rows*Row) continue;
        const Section *section = &sections[doc/SectionHeight];
        int local = doc%SectionHeight;
        int image = local>=section->origin && local<section->origin+section->height;
        if (!image && !section->text[local]) continue;
        for (size_t x=width/2+lround(19*scale); x+42*scale<width; x+=step) {
            const uint8_t *p = bgra + y*stride + x*4;
            energy[image] += fabs((double)(p[0]+2*p[1]+p[2])-(p[4]+2*p[5]+p[6]))/1020.;
            ++count[image];
        }
    }
    if (count[0]) out.textContrast = energy[0]/count[0];
    if (count[1]) out.imageContrast = energy[1]/count[1];
    return out;
}
