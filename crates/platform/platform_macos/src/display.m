// ui/display/mac/screen_mac.mm. AppKit uses points and a bottom-left
// origin. Flip both rectangles against the primary display, exactly once.
#include <stdbool.h>
#import <AppKit/AppKit.h>
#import <CoreGraphics/CoreGraphics.h>

bool RechromReadDisplay(CGDirectDisplayID display, double *values) {
  @autoreleasepool {
    NSArray<NSScreen *> *screens = NSScreen.screens;
    CGFloat top = NSMaxY(screens.firstObject.frame);
    for (NSScreen *screen in screens) {
      if ([screen.deviceDescription[@"NSScreenNumber"] unsignedIntValue] != display)
        continue;
      NSRect rects[] = {screen.frame, screen.visibleFrame};
      for (int i = 0; i < 2; ++i) {
        values[4*i] = NSMinX(rects[i]);
        values[4*i+1] = top - NSMaxY(rects[i]);
        values[4*i+2] = NSWidth(rects[i]);
        values[4*i+3] = NSHeight(rects[i]);
      }
      values[8] = CGDisplayRotation(display);
      CGColorSpaceRef space = screen.colorSpace.CGColorSpace;
      values[9] = space && CGColorSpaceIsWideGamutRGB(space);
      // ui/display/mac/screen_mac.mm:111-129. Preserve ScreenMac's
      // exception for built-in Intel panels with limited EDR headroom.
      if (@available(macOS 10.15, *)) {
        CGFloat edr = screen.maximumPotentialExtendedDynamicRangeColorComponentValue;
#if defined(__x86_64__)
        if (CGDisplayIsBuiltin(display) && edr <= 2.0)
          edr = 1.0;
#endif
        values[10] = edr;
      }
      return true;
    }
    return false;
  }
}
