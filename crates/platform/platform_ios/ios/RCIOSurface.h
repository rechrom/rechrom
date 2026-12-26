#import "RCOutput.h"

// The display worker writes BGRA directly into an IOSurface.
// Only the main queue sets layer contents.
@interface RCIOSurface : NSObject <RCOutput>
- (instancetype)initWithLayer:(CALayer *)layer;
// Main thread. Consume the latest completed image in the current transaction.
- (void)deliverPending;
@end
