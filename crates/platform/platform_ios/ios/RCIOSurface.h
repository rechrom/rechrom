#import "RCOutput.h"

// The display worker writes BGRA directly into an IOSurface.
// Only the main queue sets layer contents.
@interface RCIOSurface : NSObject <RCOutput>
- (instancetype)initWithLayer:(CALayer *)layer;
@end
