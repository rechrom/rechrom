// Only the probe target includes this file. Geometry comes from the same
// offline section definitions as the HTML, independent of both scroll states.
#import <UIKit/UIKit.h>
#import <QuartzCore/QuartzCore.h>
#import "Marker.h"

static UIColor *rgb(unsigned value, CGFloat alpha) {
    return [UIColor colorWithRed:(value >> 16) / 255.0 green:((value >> 8) & 255) / 255.0
                            blue:(value & 255) / 255.0 alpha:alpha];
}

static NSURL *fixture(NSString *name) {
    return [NSBundle.mainBundle.resourceURL URLByAppendingPathComponent:
        [@"Fixtures" stringByAppendingPathComponent:name]];
}

@interface Reference : NSObject
@property(nonatomic, copy) NSString *mode;
@property(nonatomic) NSInteger rows;
@property(nonatomic) CGFloat laneWidth;
@property(nonatomic, strong) NSArray *sections;
@property(nonatomic, strong) NSMutableDictionary<NSNumber *, UIView *> *visible;
@property(nonatomic, strong) NSMutableDictionary<NSString *, UIImage *> *images;
- (instancetype)initWithMode:(NSString *)mode rows:(NSInteger)rows;
- (void)update:(UIScrollView *)scroll;
@end

@implementation Reference
- (instancetype)initWithMode:(NSString *)mode rows:(NSInteger)rows {
    if ((self = [super init])) {
        _rows = rows;
        _mode = [mode copy];
        _visible = [NSMutableDictionary dictionary];
        _images = [NSMutableDictionary dictionary];
        NSData *data = [NSData dataWithContentsOfURL:fixture([mode stringByAppendingString:@".json"])];
        if (!data) return nil;
        _sections = [NSJSONSerialization JSONObjectWithData:data options:0 error:NULL];
        if (!_sections || (_sections.count < (rows+3)/4 && ![mode isEqual:@"ruler"])) return nil;
    }
    return self;
}

- (UIView *)element:(NSDictionary *)box width:(CGFloat)width {
    CGFloat x = [box[@"x"] doubleValue], end = [box[@"end"] doubleValue];
    // Reserve the outer gutter on the left instead of the right.
    CGRect frame = CGRectMake(x + 21, [box[@"y"] doubleValue],
        MAX(0, (end < 0 ? width + end : end) - x), [box[@"h"] doubleValue]);
    NSString *kind = box[@"kind"];
    UIColor *color = rgb((unsigned)strtol([box[@"color"] ?: @"0" UTF8String], NULL, 16), 1);
    CGFloat radius = [box[@"radius"] doubleValue];
    if ([kind isEqual:@"text"]) {
        UILabel *line = [[UILabel alloc] initWithFrame:frame];
        line.font = [UIFont fontWithName:[box[@"weight"] integerValue] >= 600 ? @"Arial-BoldMT" : @"ArialMT"
                                    size:[box[@"size"] doubleValue]];
        line.textColor = color;
        line.lineBreakMode = NSLineBreakByClipping;
        line.text = box[@"text"];
        return line;
    }
    if ([kind isEqual:@"image"]) {
        NSString *filename = box[@"image"];
        UIImage *image = self.images[filename];
        if (!image) {
            image = [UIImage imageWithContentsOfFile:fixture(filename).path];
            if (image) self.images[filename] = image;
        }
        UIImageView *view = [[UIImageView alloc] initWithImage:image];
        view.frame = frame;
        view.clipsToBounds = YES;
        view.layer.cornerRadius = radius;
        return view;
    }
    UIView *view = [[UIView alloc] initWithFrame:frame];
    view.layer.cornerRadius = radius;
    if ([kind isEqual:@"wave"]) {
        const CGPoint points[] = {{0,22}, {20,8}, {41,25}, {67,6}, {82,18}, {100,4}};
        UIBezierPath *path = [UIBezierPath bezierPath];
        for (int i=0; i<6; i++) {
            CGPoint point = CGPointMake(points[i].x * frame.size.width / 100, points[i].y);
            if (i) [path addLineToPoint:point]; else [path moveToPoint:point];
        }
        CAShapeLayer *wave = [CAShapeLayer layer];
        wave.path = path.CGPath;
        wave.lineWidth = 2;
        wave.strokeColor = rgb(0xffffff, .86).CGColor;
        wave.fillColor = nil;
        [view.layer addSublayer:wave];
    } else if ([kind isEqual:@"glass"]) {
        CAGradientLayer *gradient = [CAGradientLayer layer];
        gradient.colors = @[(id)rgb(0x101941,0).CGColor, (id)rgb(0x121a4f,.79).CGColor];
        gradient.frame = view.bounds;
        gradient.opacity = .68;
        view.clipsToBounds = YES;
        [view.layer addSublayer:gradient];
    } else {
        view.backgroundColor = color;
        if ([kind isEqual:@"card"]) {
            view.layer.shadowOffset = CGSizeMake(0,3);
            view.layer.shadowColor = rgb(0x142d50,1).CGColor;
            view.layer.shadowOpacity = .12;
            view.layer.shadowRadius = 3;
        }
    }
    return view;
}

- (UIView *)section:(NSInteger)index width:(CGFloat)width {
    NSInteger first = index*4;
    NSInteger count = MIN(4, self.rows-first);
    UIView *block = [[UIView alloc] initWithFrame:CGRectMake(0, first*Row, width, Row*count)];
    block.backgroundColor = rgb(0xf4f7fa,1);
    block.clipsToBounds = YES;
    block.userInteractionEnabled = NO;
    if (self.sections.count) {
        for (NSDictionary *box in self.sections[index])
            [block addSubview:[self element:box width:width]];
    }
    for (NSInteger j=0; j<count; ++j) {
        NSInteger i = first+j;
        if (!self.sections.count) {
            UILabel *row = [[UILabel alloc] initWithFrame:CGRectMake(0, j*Row, width, Row)];
            row.text = [NSString stringWithFormat:@"%03ld", (long)i];
            row.font = [UIFont monospacedSystemFontOfSize:self.laneWidth ? 16 : 22 weight:UIFontWeightBold];
            row.textColor = rgb(0x12634b,1);
            row.backgroundColor = rgb(i%2 ? 0xdaf3e7 : 0xebfaf0,1);
            row.textAlignment = NSTextAlignmentCenter;
            [block addSubview:row];
        }
        UIView *marker = [[UIView alloc] initWithFrame:CGRectMake(self.laneWidth ? 0 : 20, j*Row, 8, Row)];
        marker.backgroundColor = [UIColor colorWithRed:(32+6*(i%32))/255.0
            green:(60+12*(i/32))/255.0 blue:193/255.0 alpha:1];
        [block addSubview:marker];
    }
    return block;
}

- (void)update:(UIScrollView *)scroll {
    CGFloat width = self.laneWidth ?: scroll.bounds.size.width / 2;
    if (width <= 0) return;
    // Materialize at most the viewport plus one section on either side.
    NSInteger first = MAX(0, (NSInteger)floor(CGRectGetMinY(scroll.bounds)/(4*Row))-1);
    NSInteger last = MIN((self.rows-1)/4, (NSInteger)floor(CGRectGetMaxY(scroll.bounds)/(4*Row))+1);
    for (NSNumber *key in self.visible.allKeys) {
        UIView *view = self.visible[key];
        if (key.integerValue < first || key.integerValue > last || view.frame.size.width != width) {
            [view removeFromSuperview];
            [self.visible removeObjectForKey:key];
        }
    }
    for (NSInteger j=first; j<=last; j++) {
        if (self.visible[@(j)]) continue;
        UIView *view = [self section:j width:width];
        self.visible[@(j)] = view;
        [scroll addSubview:view];
    }
}
@end
