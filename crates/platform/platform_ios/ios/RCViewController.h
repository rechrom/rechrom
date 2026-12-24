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
} RCGeometry;
typedef struct {
    const char *profile, *locale, *zone, *systemVersion;
    bool tablet;
    RCGeometry geometry;
} RCConfiguration;
typedef RCScene *(*RCFactory)(void *view, const RCConfiguration *config);

@interface RCViewController : UIViewController
- (instancetype)initWithFactory:(RCFactory)factory profile:(NSURL *)directory;
- (void)setActive:(BOOL)active;
- (void)openURL:(NSURL *)url;
- (void)disconnect;
@end
