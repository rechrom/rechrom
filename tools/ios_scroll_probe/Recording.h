// Private to the diagnostic target. A serial writer owns CSV, trace draining
// and the submit/present join. No frame buffer or UIKit view escapes a callback.
#import <QuartzCore/QuartzCore.h>
#import "Marker.h"
#include <os/lock.h>
#include <stdio.h>
#include <stdatomic.h>

extern uint32_t rechrom_probe_toolbar_height(void);
extern bool rechrom_probe_trace_start(double (*clock)(void));
extern bool rechrom_probe_trace_stop(void (*emit)(const char *, double, double, double),
                                     void (*fling)(double, double, double, double, double));

#define SAMPLE_FIELDS(D,I) \
    D(t) D(model) D(period) I(sequence) I(contact) I(phase) I(flags) \
    D(x) D(y) D(vx) D(vy) D(target) D(width) D(height) D(scale) D(duration) \
    D(delivery) I(batch) I(batchCount) I(active) I(touchType) D(pressure) D(radius) \
    D(native) D(rc) D(display) D(targetTime) D(deadline) D(panX) D(panY) D(rate) \
    D(contentHeight) I(gesture) I(hasPan) I(recognized) I(rebased) I(released) \
    D(sampleTime) I(osMajor) I(osMinor) I(simulator) I(source) D(refreshHz) I(valid)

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
static Observation displayed = {.y=NAN, .flow=NAN, .anchor=NAN};
static _Atomic(uint64_t) gesture;
static double lastPeriod;

static Observation observation(void) {
    os_unfair_lock_lock(&observationLock);
    Observation value = displayed;
    os_unfair_lock_unlock(&observationLock);
    return value;
}

static NSURL *documents(void) {
    return [NSFileManager.defaultManager URLsForDirectory:NSDocumentDirectory
                                                inDomains:NSUserDomainMask].firstObject;
}

static void writeSample(Sample s) {
    s.source = modeIndex;
#define F(key) ",%.17g"
#define U(key) ",%llu"
#define ARG(key) ,s.key
    fprintf(logFile, "%s" SAMPLE_FIELDS(F,U) "\n", s.event SAMPLE_FIELDS(ARG,ARG));
#undef F
#undef U
#undef ARG
}

// Callbacks may arrive on different threads, even before the CPU observer.
// Sequence is the only join key. A presented invalid marker replaces the
// previous reading with NaN. Never display an old value as a fresh one.
static void joinFrame(Sample s) {
    static NSMutableDictionary<NSNumber *,NSValue *> *submitted;
    static NSMutableDictionary<NSNumber *,NSNumber *> *shown;
    if (!submitted) {
        submitted = [NSMutableDictionary dictionary];
        shown = [NSMutableDictionary dictionary];
    }
    NSNumber *key = @(s.sequence);
    if (!strcmp(s.event, "submit")) {
        Observation value = {s.sequence, s.y, 0, s.width, s.height, s.scale, s.contentHeight, s.panY, s.panX};
        submitted[key] = [NSValue valueWithBytes:&value objCType:@encode(Observation)];
    } else {
        shown[key] = @(s.t);
    }
    if (submitted[key] && shown[key]) {
        Observation value;
        [submitted[key] getValue:&value size:sizeof value];
        value.time = shown[key].doubleValue;
        os_unfair_lock_lock(&observationLock);
        if (value.time > displayed.time) displayed = value;
        os_unfair_lock_unlock(&observationLock);
        [submitted removeObjectForKey:key];
        [shown removeObjectForKey:key];
    }
    // Skipped drawables have no presentedTime. Bound stale unmatched entries.
    for (NSMutableDictionary *items in @[submitted, shown]) {
        if (items.count > 32) {
            for (NSNumber *serial in items.allKeys)
                if (serial.unsignedLongLongValue + 16 < s.sequence) [items removeObjectForKey:serial];
        }
    }
}

static void record(Sample s) {
    if (!s.gesture) s.gesture = atomic_load(&gesture);
    dispatch_async(writer, ^{
        if (!strcmp(s.event, "submit") || !strcmp(s.event, "presented")) joinFrame(s);
        writeSample(s);
        if (!strcmp(s.event, "ready") || !strcmp(s.event, "session")) fflush(logFile);
    });
}

static void emitTrace(const char *name, double t, double duration, double count) {
    // Rust supplies static span names and emits synchronously on the writer.
    writeSample((Sample){.event=name, .t=t, .x=count, .duration=duration});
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
    });
}

static BOOL openRecording(NSUserDefaults *settings) {
    writer = dispatch_queue_create("org.rechrom.scrollprobe.csv", DISPATCH_QUEUE_SERIAL);
    traceEnabled = [settings boolForKey:@"trace"];
    measureQuality = modeIndex != 0 || [settings boolForKey:@"quality"];
    NSURL *path = [documents() URLByAppendingPathComponent:@"scroll.csv"];
    NSFileManager *files = NSFileManager.defaultManager;
    if ([files fileExistsAtPath:path.path]) {
        NSURL *dir = [[documents() URLByAppendingPathComponent:@"History"]
            URLByAppendingPathComponent:NSUUID.UUID.UUIDString];
        if (![files createDirectoryAtURL:dir withIntermediateDirectories:YES attributes:nil error:NULL] ||
            ![files moveItemAtURL:path toURL:[dir URLByAppendingPathComponent:@"scroll.csv"] error:NULL])
            return NO;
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

void rc_probe_metal(const char *event, uint64_t serial, double time, const uint8_t *bgra,
                    size_t width, size_t height, size_t stride, double duration, double scale) {
    Sample s = {.event=event, .t=time, .sequence=serial, .width=width, .height=height,
                .scale=scale, .duration=duration, .y=NAN, .contentHeight=NAN, .panY=NAN, .panX=NAN};
    if (bgra) {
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
    record(s);
}

void rc_probe_tick(double model, double period, bool input, double start, double end) {
    lastPeriod = period;
    record((Sample){.event="tick", .t=start, .model=model, .period=period,
                    .flags=input, .duration=end-start});
}
