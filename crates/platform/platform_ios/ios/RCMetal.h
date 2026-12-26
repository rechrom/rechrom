#import "RCOutput.h"
#import <QuartzCore/CAMetalLayer.h>
#import <QuartzCore/CAMetalDisplayLink.h>

// Owned by RCSurface. Only the main queue changes the layer or scene.
@interface RCMetal : NSObject <RCOutput>
- (instancetype)initWithLayer:(CAMetalLayer *)layer;
- (CAMetalDisplayLink *)newDisplayLink API_AVAILABLE(ios(17.0));
- (void)offerDrawable:(id<CAMetalDrawable>)drawable;
@end
