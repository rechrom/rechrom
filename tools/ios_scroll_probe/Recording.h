// Private to the diagnostic target. A serial writer owns CSV, trace draining
// and submitted pixel observations. No frame buffer or UIKit view escapes a callback.
#import <QuartzCore/QuartzCore.h>
#import "Marker.h"
#import "RCOutput.h"
#import <CommonCrypto/CommonDigest.h>
#include <os/lock.h>
#include <stdio.h>
#include <stdatomic.h>

extern uint32_t rechrom_probe_toolbar_height(void);
extern bool rechrom_probe_trace_start(double (*clock)(void));
extern bool rechrom_probe_trace_stop(void (*emit)(const char *, double, double, double, uint64_t),
                                     void (*fling)(double, double, double, double, double));

#define SAMPLE_FIELDS(D,I) \
    D(t) D(model) D(period) I(sequence) I(contact) I(phase) I(flags) \
    D(x) D(y) D(vx) D(vy) D(target) D(width) D(height) D(scale) D(duration) \
    D(delivery) I(batch) I(batchCount) I(active) I(touchType) D(pressure) D(radius) \
    D(native) D(rc) D(display) D(targetTime) D(deadline) D(panX) D(panY) D(rate) \
    D(contentHeight) I(gesture) I(hasPan) I(recognized) I(rebased) I(released) \
    D(sampleTime) I(osMajor) I(osMinor) I(simulator) I(source) D(refreshHz) I(valid) I(iosurface)

typedef struct {
    const char *event;
#define D(key) double key;
#define I(key) uint64_t key;
    SAMPLE_FIELDS(D,I)
#undef I
#undef D
} Sample;

typedef struct {
    uint64_t serial;
    double y, time, width, height, scale, flow, anchor, image;
} Observation;

static dispatch_queue_t writer;
static FILE *logFile;
static BOOL traceEnabled, tracing, measureQuality;
static NSUInteger modeIndex, rowCount;
enum { Online = 4 };
// Filled once from the same immutable manifest as the UIKit reference.
static Section sections[96];
static void readBands(NSArray *boxes) {
    for (NSUInteger i=0; i<MIN(96,boxes.count); ++i) {
        Section *part = &sections[i];
        for (NSDictionary *box in boxes[i]) {
            int y = [box[@"y"] intValue], height = [box[@"h"] intValue];
            if (y<0 || y>=SectionHeight || height<=0 || height>SectionHeight-y) continue;
            if ([box[@"kind"] isEqual:@"text"]) {
                memset(part->text+y, 1, height);
            } else if ([box[@"kind"] isEqual:@"image"] && [box[@"end"] intValue]<0) {
                part->origin = y;
                part->height = height;
                part->sky = [box[@"sky"] intValue];
            }
        }
    }
}
static os_unfair_lock observationLock = OS_UNFAIR_LOCK_INIT;
static Observation latestSubmission = {.y=NAN, .flow=NAN, .anchor=NAN};
static _Atomic(uint64_t) gesture;
static double lastPeriod;

static Observation observation(void) {
    os_unfair_lock_lock(&observationLock);
    Observation value = latestSubmission;
    os_unfair_lock_unlock(&observationLock);
    return value;
}

static NSURL *documents(void) {
    return [NSFileManager.defaultManager URLsForDirectory:NSDocumentDirectory
                                                inDomains:NSUserDomainMask].firstObject;
}

static void writeSample(Sample s) {
    s.source = modeIndex;
    s.iosurface = 1; // Distinguish these submissions from historical drawable traces.
#define F(key) ",%.17g"
#define U(key) ",%llu"
#define ARG(key) ,s.key
    fprintf(logFile, "%s" SAMPLE_FIELDS(F,U) "\n", s.event SAMPLE_FIELDS(ARG,ARG));
#undef F
#undef U
#undef ARG
}

// CALayer has no per-image presentation timestamp. Publish the submitted
// marker, including NaN for an invalid read, without claiming it was shown.
static void observeSubmission(Sample s) {
    Observation value = {s.sequence, s.y, s.t, s.width, s.height, s.scale,
                         s.contentHeight, s.panY, s.panX};
    os_unfair_lock_lock(&observationLock);
    if (value.time > latestSubmission.time) latestSubmission = value;
    os_unfair_lock_unlock(&observationLock);
}

static void record(Sample s) {
    if (!s.gesture) s.gesture = atomic_load(&gesture);
    s.simulator = TARGET_OS_SIMULATOR;
    dispatch_async(writer, ^{
        if (!strcmp(s.event, "submit")) observeSubmission(s);
        writeSample(s);
        if (!strcmp(s.event, "ready") || !strcmp(s.event, "session") ||
            !strcmp(s.event, "onlineTitle") ||
            !strcmp(s.event, "layout")) fflush(logFile);
    });
}

static void emitTrace(const char *name, double t, double duration, double count, uint64_t sequence) {
    // Rust supplies static span names and emits synchronously on the writer.
    writeSample((Sample){.event=name, .t=t, .x=count, .duration=duration, .sequence=sequence});
}

// The engine calculates this step after host delivery. Never substitute a
// native scroll-view velocity or target for an unobserved browser fling.
static void emitFling(double t, double vx, double vy, double firstStep, double current) {
    writeSample((Sample){.event="fling", .t=t, .vx=vx, .vy=vy, .duration=firstStep, .y=current});
}

static void startTrace(void) {
    if (traceEnabled) dispatch_async(writer, ^{
        if (!tracing) tracing = rechrom_probe_trace_start(CACurrentMediaTime);
    });
}

// Optional transfer sidecars for devices where a large devicectl read fails.
// Only read flushed/archived data. Never replace the original CSV.
static void exportParts(NSURL *csv, NSString *name) {
    if (![NSUserDefaults.standardUserDefaults boolForKey:@"exportParts"]) return;
    NSFileManager *files = NSFileManager.defaultManager;
    NSURL *cache = [files URLsForDirectory:NSCachesDirectory inDomains:NSUserDomainMask].firstObject;
    NSURL *dir = [cache URLByAppendingPathComponent:name];
    if (![files createDirectoryAtURL:dir withIntermediateDirectories:YES attributes:nil error:NULL]) return;
    NSFileHandle *input = [NSFileHandle fileHandleForReadingFromURL:csv error:NULL];
    if (!input) return;
    NSMutableArray *manifest = [NSMutableArray array];
    for (;;) {
        @autoreleasepool {
            NSData *part = [input readDataUpToLength:1024*1024 error:NULL];
            if (!part.length) break;
            unsigned char digest[CC_SHA256_DIGEST_LENGTH];
            CC_SHA256(part.bytes, (CC_LONG)part.length, digest);
            NSMutableString *key = [NSMutableString string];
            for (int i=0; i<CC_SHA256_DIGEST_LENGTH; ++i) [key appendFormat:@"%02x",digest[i]];
            NSURL *file = [dir URLByAppendingPathComponent:key];
            if (![files fileExistsAtPath:file.path] && ![part writeToURL:file atomically:YES]) return;
            [manifest addObject:key];
        }
    }
    NSNumber *size = [files attributesOfItemAtPath:csv.path error:NULL][NSFileSize];
    if (!size || input.offsetInFile != size.unsignedLongLongValue) return;
    NSData *index = [NSJSONSerialization dataWithJSONObject:@{@"bytes":size, @"parts":manifest}
                                                    options:0 error:NULL];
    [index writeToURL:[dir URLByAppendingPathComponent:@"index.json"] atomically:YES];
}

static NSString *partsName;
static void saveRecording(const char *reason) {
    double time = CACurrentMediaTime();
    dispatch_async(writer, ^{
        if (tracing) {
            if (!rechrom_probe_trace_stop(emitTrace, emitFling))
                writeSample((Sample){.event="traceError", .t=time});
            tracing = NO;
        }
        writeSample((Sample){.event=reason, .t=time});
        fflush(logFile);
        exportParts([documents() URLByAppendingPathComponent:@"scroll.csv"], partsName);
    });
}

static BOOL openRecording(NSUserDefaults *settings) {
    writer = dispatch_queue_create("org.rechrom.scrollprobe.csv", DISPATCH_QUEUE_SERIAL);
    traceEnabled = [settings boolForKey:@"trace"];
    partsName = [NSString stringWithFormat:@"Probe-%ld", (long)[settings integerForKey:@"probeSession"]];
    measureQuality = modeIndex != 0 || [settings boolForKey:@"quality"];
    NSURL *path = [documents() URLByAppendingPathComponent:@"scroll.csv"];
    NSFileManager *files = NSFileManager.defaultManager;
    if ([files fileExistsAtPath:path.path]) {
        NSURL *dir = [[documents() URLByAppendingPathComponent:@"History"]
            URLByAppendingPathComponent:NSUUID.UUID.UUIDString];
        if (![files createDirectoryAtURL:dir withIntermediateDirectories:YES attributes:nil error:NULL] ||
            ![files moveItemAtURL:path toURL:[dir URLByAppendingPathComponent:@"scroll.csv"] error:NULL])
            return NO;
        exportParts([dir URLByAppendingPathComponent:@"scroll.csv"],
                    [partsName stringByAppendingString:@"-previous"]);
    }
    logFile = fopen(path.fileSystemRepresentation, "w");
    if (!logFile) return NO;
    setvbuf(logFile, NULL, _IOFBF, 65536);
#define LABEL(key) "," #key
    fputs("event" SAMPLE_FIELDS(LABEL,LABEL) "\n", logFile);
#undef LABEL
    NSOperatingSystemVersion os = NSProcessInfo.processInfo.operatingSystemVersion;
    record((Sample){.event="session", .t=CACurrentMediaTime(), .osMajor=os.majorVersion,
                    .osMinor=os.minorVersion, .simulator=TARGET_OS_SIMULATOR,
                    .sequence=[settings integerForKey:@"probeSession"]});
    return YES;
}
#undef SAMPLE_FIELDS

static Sample outputSample(const char *event, uint64_t serial, double time, const uint8_t *bgra,
                           size_t width, size_t height, size_t stride, double duration, double scale) {
    Sample s = {.event=event, .t=time, .sequence=serial, .width=width, .height=height,
                .scale=scale, .duration=duration, .y=NAN, .contentHeight=NAN, .panY=NAN, .panX=NAN};
    // A live document has no encoded ruler. Keep y unknown even if an
    // unrelated page pixel happens to look like a fixture marker.
    if (bgra && modeIndex != Online) {
        double begin = CACurrentMediaTime();
        s.y = decode(bgra, width, height, stride, scale);
        s.valid = isfinite(s.y);
        if (s.valid && (measureQuality || s.y == 0)) {
            Quality q = inspectContent(bgra, width, height, stride, scale, s.y);
            s.panY = q.offset;
            if (s.y == 0) s.contentHeight = layoutHeight(bgra, stride, height, scale, rowCount*Row);
            if (modeIndex) {
                Detail d = inspectImages(bgra, width, height, stride, scale, s.y, sections, (int)rowCount);
                if (d.expected && d.expected == d.found) s.panX = d.imageOffset;
                record((Sample){.event="image", .t=begin, .sequence=serial, .valid=isfinite(s.panX),
                                .y=d.imageOffset, .target=s.y, .active=d.found, .batchCount=d.expected,
                                .vx=d.textContrast, .vy=d.imageContrast});
            }
            record((Sample){.event="quality", .t=begin, .sequence=serial, .valid=isfinite(q.offset),
                            .x=q.blank, .y=q.offset, .vx=q.contrast, .duration=CACurrentMediaTime()-begin});
        }
    }
    return s;
}

void rc_probe_output(const char *event, uint64_t serial, double time, const uint8_t *bgra,
                    size_t width, size_t height, size_t stride, double duration, double scale) {
    record(outputSample(event, serial, time, bgra, width, height, stride, duration, scale));
}

RCProbeSubmission rc_probe_iosurface(const RCOutputFrame *frame, uint64_t sequence) {
    Sample sample = outputSample("submit", sequence, 0, (const uint8_t *)frame->pixels,
                                 frame->width, frame->height, frame->rowBytes, 0, frame->scale);
    return ^(double time) {
        Sample submitted = sample;
        submitted.t = time;
        record(submitted);
    };
}

// Main thread only. This records an assignment even if CA later coalesces it.
static uint64_t assignedSequence;
void rc_probe_assigned(uint64_t sequence, double time) {
    assignedSequence = sequence;
    if (!traceEnabled) return;
    record((Sample){.event="assigned", .t=time, .sequence=sequence});
}

// Always retain the pre-commit sample, even with the engine trace off.
void rc_probe_wait(RCFrameWait wait, double model, double limit, double entry) {
    record((Sample){.event="frameWait", .model=model, .deadline=limit,
                    .t=wait.calls ? wait.start : entry, .duration=wait.end-wait.start,
                    .delivery=wait.signal, .batchCount=wait.calls, .sequence=assignedSequence,
                    .flags=wait.timedOut | (wait.expired << 1)});
}

void rc_probe_tick(double model, double period, bool input, bool animationTick, double start, double end) {
    lastPeriod = period;
    record((Sample){.event="tick", .t=start, .model=model, .period=period,
                    .flags=input, .active=animationTick, .duration=end-start});
}
