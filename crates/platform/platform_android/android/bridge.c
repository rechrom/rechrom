// The only JNI boundary. Native entry points are called by BrowserView on
// its Looper. Worker threads retain a global reference, never a JNIEnv.
#include <android/log.h>
#include <android/native_window_jni.h>
#include <errno.h>
#include <jni.h>
#include <pthread.h>
#include <stdbool.h>
#include <stdint.h>
#include <stdlib.h>
#include <string.h>
#include <sys/prctl.h>
#include <sys/resource.h>

typedef struct Scene Scene;
typedef struct {
    uint32_t width, height;
    double scale;
    int32_t x, y, screen_width, screen_height;
    uint32_t refresh_millihertz;
    uint16_t angle;
} Geometry;
typedef struct {
    const char *profile, *locale, *zone, *version;
    bool tablet;
    int32_t touch_points;
    uint32_t touch_slop, min_fling, max_fling;
    Geometry geometry;
} Configuration;
typedef struct {
    JavaVM *vm;
    jobject view;
    jmethodID wake, request, deadline, finish, title, caret, cancel_composition, editable, read, write;
} Host;

extern Scene *rc_android_create(Host *, const Configuration *);
extern void rc_android_destroy(Scene *);
extern void rc_android_surface(Scene *, ANativeWindow *, const Geometry *, bool);
extern void rc_android_suspend(Scene *);
extern void rc_android_focus(Scene *, bool);
extern void rc_android_pump(Scene *);
extern void rc_android_redraw(Scene *);
extern void rc_android_open(Scene *, const uint16_t *, size_t);
extern void rc_android_back(Scene *);
extern void rc_android_deadline(Scene *);
extern void rc_android_tick(Scene *, uint64_t, uint64_t, uint64_t);
extern void rc_android_touch(Scene *, int32_t, size_t, int32_t, const int64_t *, const float *, size_t, size_t);
extern void rc_android_key(Scene *, const uint16_t *, size_t, uint8_t, int32_t, bool, bool);
extern void rc_android_text(Scene *, uint8_t, uint64_t, const uint16_t *, size_t, size_t, size_t);
extern void rc_android_paste_data(void *, bool, const uint16_t *, size_t);

void rc_error(const char *message) {
    __android_log_write(ANDROID_LOG_ERROR, "Rechrom", message);
}
void rc_display_priority(void) {
    setpriority(PRIO_PROCESS, 0, -4);
}

// jni_zero::AttachCurrentThread and base::TerminateOnThread. A native worker
// may wake many views during its lifetime. Only the thread that attached
// needs to detach, even if the last view has already been released.
static pthread_once_t key_once = PTHREAD_ONCE_INIT;
static pthread_key_t attached_vm;
static int key_error;

static void detach_thread(void *value) {
    JavaVM *vm = value;
    (*vm)->DetachCurrentThread(vm);
}
static void create_attachment_key(void) {
    key_error = pthread_key_create(&attached_vm, detach_thread);
}

typedef struct { JNIEnv *env; bool detach_on_return; } Call;
static Call begin(Host *host) {
    Call call = {0};
    JavaVM *vm = host->vm;
    jint status = (*vm)->GetEnv(vm, (void **)&call.env, JNI_VERSION_1_6);
    if (status == JNI_OK) return call;
    if (status != JNI_EDETACHED) return (Call){0};

    char name[16];
    JavaVMAttachArgs args = {
        .version = JNI_VERSION_1_6,
        .name = prctl(PR_GET_NAME, name) == 0 ? name : NULL,
    };
    if ((*vm)->AttachCurrentThread(vm, &call.env, &args) != JNI_OK)
        return (Call){0};
    // If TLS is exhausted, still balance this attachment before returning.
    call.detach_on_return = pthread_once(&key_once, create_attachment_key) != 0 ||
                            key_error != 0 || pthread_setspecific(attached_vm, vm) != 0;
    return call;
}
static bool end(Host *host, Call call) {
    JNIEnv *env = call.env;
    bool ok = env && !(*env)->ExceptionCheck(env);
    if (env && !ok) {
        (*env)->ExceptionDescribe(env);
        (*env)->ExceptionClear(env);
    }
    if (call.detach_on_return) detach_thread(host->vm);
    return ok;
}
void rc_release(Host *host) {
    Call c = begin(host);
    if (c.env) (*c.env)->DeleteGlobalRef(c.env, host->view);
    end(host, c);
    free(host);
}
static Host *retain_view(JNIEnv *env, jobject view) {
    Host *host = calloc(1, sizeof(*host));
    if (!host) return NULL;
    jclass type = (*env)->GetObjectClass(env, view);
    if (!type || (*env)->GetJavaVM(env, &host->vm) != JNI_OK) goto failed;
#define METHOD(field, name, signature) \
    if (!(host->field = (*env)->GetMethodID(env, type, name, signature))) goto failed
    METHOD(wake, "wake", "()V");
    METHOD(request, "requestFrame", "()V");
    METHOD(deadline, "scheduleDeadline", "(J)V");
    METHOD(finish, "closeWindow", "()V");
    METHOD(title, "windowTitle", "(Ljava/lang/String;)V");
    METHOD(caret, "caret", "(DDDD)V");
    METHOD(cancel_composition, "cancelComposition", "()V");
    METHOD(editable, "editable", "(JLjava/lang/String;IIII)V");
    METHOD(read, "readClipboard", "()[Ljava/lang/String;");
    METHOD(write, "writeClipboard", "(Ljava/lang/String;Ljava/lang/String;)Z");
#undef METHOD
    host->view = (*env)->NewGlobalRef(env, view);
    if (host->view) return host;
failed:
    free(host);
    return NULL;
}
static void notify(Host *host, jmethodID method) {
    Call c = begin(host);
    if (c.env) (*c.env)->CallVoidMethod(c.env, host->view, method);
    end(host, c);
}
void rc_wake(Host *host) { notify(host, host->wake); }
void rc_request_vsync(Host *host) { notify(host, host->request); }
void rc_cancel_composition(Host *host) { notify(host, host->cancel_composition); }
void rc_finish(Host *host) { notify(host, host->finish); }
void rc_deadline(Host *host, int64_t ms) {
    Call c = begin(host);
    if (c.env) (*c.env)->CallVoidMethod(c.env, host->view, host->deadline, (jlong)ms);
    end(host, c);
}
void rc_set_title(Host *host, const uint16_t *data, size_t len) {
    Call c = begin(host);
    JNIEnv *env = c.env;
    if (!env) return;
    jstring title = (*env)->NewString(env, data, len);
    if (title) {
        (*env)->CallVoidMethod(env, host->view, host->title, title);
        (*env)->DeleteLocalRef(env, title);
    }
    end(host, c);
}
void rc_caret(Host *host, double x, double y, double w, double h) {
    Call c = begin(host);
    if (c.env) (*c.env)->CallVoidMethod(c.env, host->view, host->caret, x, y, w, h);
    end(host, c);
}
void rc_editable(Host *host, uint64_t sequence, const uint16_t *data, size_t length,
                 size_t start, size_t stop, int32_t marked_start, int32_t marked_end) {
    Call c = begin(host);
    JNIEnv *env = c.env;
    if (!env) return;
    jstring value = data ? (*env)->NewString(env, data, length) : NULL;
    if (!data || value)
        (*env)->CallVoidMethod(env, host->view, host->editable, (jlong)sequence, value,
                               (jint)start, (jint)stop, marked_start, marked_end);
    if (value) (*env)->DeleteLocalRef(env, value);
    end(host, c);
}
bool rc_read(Host *host, void *snapshot) {
    Call c = begin(host);
    JNIEnv *env = c.env;
    if (!env) return false;
    jobjectArray clip = (*env)->CallObjectMethod(env, host->view, host->read);
    if (clip) {
        jsize count = (*env)->GetArrayLength(env, clip);
        for (jsize i = 0; i < count && i < 2; ++i) {
            jstring s = (*env)->GetObjectArrayElement(env, clip, i);
            if (!s) break;
            const jchar *chars = (*env)->GetStringChars(env, s, NULL);
            if (!chars) {
                (*env)->DeleteLocalRef(env, s);
                break;
            }
            rc_android_paste_data(snapshot, i == 1, chars, (*env)->GetStringLength(env, s));
            (*env)->ReleaseStringChars(env, s, chars);
            (*env)->DeleteLocalRef(env, s);
        }
        (*env)->DeleteLocalRef(env, clip);
    }
    return end(host, c) && clip != NULL;
}
bool rc_write(Host *host, const uint16_t *text, size_t len, const uint16_t *html, size_t html_len) {
    Call c = begin(host);
    JNIEnv *env = c.env;
    if (!env) return false;
    jstring plain = (*env)->NewString(env, text, len);
    jstring rich = plain && html_len ? (*env)->NewString(env, html, html_len) : NULL;
    bool ok = plain && (!html_len || rich) &&
        (*env)->CallBooleanMethod(env, host->view, host->write, plain, rich);
    if (plain) (*env)->DeleteLocalRef(env, plain);
    if (rich) (*env)->DeleteLocalRef(env, rich);
    return end(host, c) && ok;
}

// SurfaceView requests RGBA_8888. A Surface transition may invalidate the
// buffer dimensions between a render and swap. Never scale stale frames.
int32_t rc_present(ANativeWindow *window, const uint32_t *src, uint32_t width, uint32_t height) {
    if (ANativeWindow_getWidth(window) != (int32_t)width ||
        ANativeWindow_getHeight(window) != (int32_t)height) return -EINVAL;
    ANativeWindow_Buffer dst;
    int32_t status = ANativeWindow_lock(window, &dst, NULL);
    if (status != 0) return status;
    bool valid = dst.width == (int32_t)width && dst.height == (int32_t)height &&
        dst.stride >= dst.width && dst.bits &&
        (dst.format == WINDOW_FORMAT_RGBA_8888 || dst.format == WINDOW_FORMAT_RGBX_8888);
    if (valid) {
        for (size_t y = 0; y < height; ++y)
            memcpy((uint32_t *)dst.bits + y * dst.stride, src + y * width, width * sizeof(*src));
    }
    status = ANativeWindow_unlockAndPost(window);
    return valid ? status : -EINVAL;
}

#define JNI(name) Java_org_rechrom_platform_BrowserView_##name
#define SCENE ((Scene *)(intptr_t)scene)
// Layout is shared with BrowserView.syncSurface(). Pass integers across JNI,
// including density in dpi and frequency in millihertz.
static Geometry geometry(JNIEnv *env, jintArray values) {
    jint v[9] = {0};
    (*env)->GetIntArrayRegion(env, values, 0, 9, v);
    return (Geometry){v[0], v[1], v[2] / 160.0, v[3], v[4], v[5], v[6], v[7], v[8]};
}
JNIEXPORT jlong JNICALL JNI(nativeCreate)(JNIEnv *env, jobject view, jstring profile, jstring locale,
        jstring zone, jstring version, jboolean tablet, jint points, jint touch_slop,
        jint min_fling, jint max_fling, jintArray metrics) {
    Configuration config = {.tablet = tablet, .touch_points = points,
        .touch_slop = touch_slop, .min_fling = min_fling, .max_fling = max_fling,
        .geometry = geometry(env, metrics)};
    Scene *scene = NULL;
    if (!(config.profile = (*env)->GetStringUTFChars(env, profile, NULL))) goto done;
    if (!(config.locale = (*env)->GetStringUTFChars(env, locale, NULL))) goto done;
    if (!(config.zone = (*env)->GetStringUTFChars(env, zone, NULL))) goto done;
    if (!(config.version = (*env)->GetStringUTFChars(env, version, NULL))) goto done;
    Host *host = retain_view(env, view);
    if (host) scene = rc_android_create(host, &config);
done:
    if (config.profile) (*env)->ReleaseStringUTFChars(env, profile, config.profile);
    if (config.locale) (*env)->ReleaseStringUTFChars(env, locale, config.locale);
    if (config.zone) (*env)->ReleaseStringUTFChars(env, zone, config.zone);
    if (config.version) (*env)->ReleaseStringUTFChars(env, version, config.version);
    return (jlong)(intptr_t)scene;
}
#define SIMPLE(name, fn) \
    JNIEXPORT void JNICALL JNI(name)(JNIEnv *env, jobject view, jlong scene) { fn(SCENE); }
SIMPLE(nativeDestroy, rc_android_destroy)
SIMPLE(nativeSuspend, rc_android_suspend)
SIMPLE(nativeRedraw, rc_android_redraw)
SIMPLE(nativeBack, rc_android_back)
SIMPLE(nativePump, rc_android_pump)
SIMPLE(nativeDeadline, rc_android_deadline)
JNIEXPORT void JNICALL JNI(nativeOpen)(JNIEnv *env, jobject view, jlong scene, jstring url) {
    const jchar *data = (*env)->GetStringChars(env, url, NULL);
    if (!data) return;
    rc_android_open(SCENE, data, (*env)->GetStringLength(env, url));
    (*env)->ReleaseStringChars(env, url, data);
}
JNIEXPORT void JNICALL JNI(nativeFocus)(JNIEnv *env, jobject view, jlong scene, jboolean active) {
    rc_android_focus(SCENE, active);
}
JNIEXPORT void JNICALL JNI(nativeSurface)(JNIEnv *env, jobject view, jlong scene,
        jobject surface, jintArray metrics, jboolean resume) {
    Geometry g = geometry(env, metrics);
    ANativeWindow *window = ANativeWindow_fromSurface(env, surface);
    if (window) rc_android_surface(SCENE, window, &g, resume);
}
JNIEXPORT void JNICALL JNI(nativeTick)(JNIEnv *env, jobject view, jlong scene, jlong age, jlong period, jlong until_display) {
    rc_android_tick(SCENE, age, period, until_display);
}
JNIEXPORT void JNICALL JNI(nativeTouch)(JNIEnv *env, jobject view, jlong scene,
        jint action, jint index, jint device, jlongArray ages, jfloatArray data, jint count, jint rows) {
    if (action == 3) {
        rc_android_touch(SCENE, action, 0, device, NULL, NULL, 0, 0);
        return;
    }
    if (count < 1 || count > 16 || rows < 1 ||
        rows > (*env)->GetArrayLength(env, ages) ||
        rows > (*env)->GetArrayLength(env, data) / (count * 7)) return;
    jlong *timestamps = (*env)->GetLongArrayElements(env, ages, NULL);
    if (!timestamps) return;
    jfloat *samples = (*env)->GetFloatArrayElements(env, data, NULL);
    if (samples) {
        rc_android_touch(SCENE, action, index, device, timestamps, samples, count, rows);
        (*env)->ReleaseFloatArrayElements(env, data, samples, JNI_ABORT);
    }
    (*env)->ReleaseLongArrayElements(env, ages, timestamps, JNI_ABORT);
}
JNIEXPORT void JNICALL JNI(nativeKey)(JNIEnv *env, jobject view, jlong scene,
        jstring name, jint flags, jint code, jboolean down, jboolean repeat) {
    const jchar *key = (*env)->GetStringChars(env, name, NULL);
    if (!key) return;
    rc_android_key(SCENE, key, (*env)->GetStringLength(env, name), flags, code, down, repeat);
    (*env)->ReleaseStringChars(env, name, key);
}
JNIEXPORT void JNICALL JNI(nativeText)(JNIEnv *env, jobject view, jlong scene,
        jint kind, jlong sequence, jstring text, jint start, jint stop) {
    const jchar *data = (*env)->GetStringChars(env, text, NULL);
    if (!data) return;
    rc_android_text(SCENE, kind, sequence, data, (*env)->GetStringLength(env, text), start, stop);
    (*env)->ReleaseStringChars(env, text, data);
}
