#import <UIKit/UIKit.h>
#include <stdbool.h>
#include <stdint.h>

// C layout is shared with platform_ios. Strings are borrowed for the duration
// of the factory call. Dimensions of the surface are pixels, positions are DIPs.
typedef struct RCScene RCScene;
typedef struct {
    uint32_t width, height;
    double scale;
    int32_t x, y, screenWidth, screenHeight;
    uint32_t hz;
    uint16_t angle;
    bool p3;
    uint32_t safeTop, safeBottom; // DIPs inside the output surface
} RCGeometry;
typedef struct {
    const char *profile, *locale, *zone, *systemVersion;
    bool tablet;
    bool reduceMotion;
    RCGeometry geometry;
} RCConfiguration;
typedef RCScene *(*RCFactory)(void *view, const RCConfiguration *config);

// Opt in per window. Embedders using a regular UIWindow keep immediate pans.
@interface RCGestureWindow : UIWindow
- (BOOL)enableGestureArbitration;
@end

@interface RCViewController : UIViewController
- (instancetype)initWithFactory:(RCFactory)factory profile:(NSURL *)directory;
- (void)setActive:(BOOL)active;
- (void)openURL:(NSURL *)url;
- (void)disconnect;
@end
