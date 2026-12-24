#import "RCBridge.h"
#import <stdatomic.h>

// The native text client supplies UIKit's UTF-16 document and marked range.
// Rechrom retains the DOM selection and paints all text, including preedit.
static void sendText(RCScene *scene, RCTextPhase phase, NSString *value, NSRange selection) {
    if (!scene) return;
    NSUInteger length = value.length;
    if (length > SIZE_MAX / sizeof(unichar)) return;
    NSMutableData *units = [NSMutableData dataWithLength:length * sizeof(unichar)];
    if (length) [value getCharacters:units.mutableBytes range:NSMakeRange(0, length)];
    rc_text(scene, phase, units.bytes, length, selection.location, NSMaxRange(selection));
}

static atomic_uchar modifierState;
uint8_t rc_modifiers(void) { return atomic_load(&modifierState); }

static uint8_t modifierBits(UIKeyModifierFlags flags) {
    return ((flags & UIKeyModifierShift) ? 1 : 0) |
           ((flags & UIKeyModifierControl) ? 2 : 0) |
           ((flags & UIKeyModifierAlternate) ? 4 : 0) |
           ((flags & UIKeyModifierCommand) ? 8 : 0) |
           ((flags & UIKeyModifierAlphaShift) ? 16 : 0);
}

static void command(RCScene *scene, NSString *key, uint8_t flags) {
    if (!scene) return;
    rc_key(scene, key.UTF8String, flags, 0, true, false);
    rc_key(scene, key.UTF8String, flags, 0, false, false);
}

void rc_editable(void *view, const uint16_t *text, size_t length, size_t start, size_t end, bool marked) {
    RCSurface *surface = (__bridge RCSurface *)view;
    NSString *value = text ? [[NSString alloc] initWithCharacters:text length:length] : nil;
    start = MIN(start, length);
    end = MIN(MAX(start, end), length);
    surface.accessibilityElements = value ? @[surface.content, surface.editor] : @[surface.content];
    [surface.editor syncText:value selection:NSMakeRange(start, end - start) marked:marked];
    if (!value && surface.active && !surface.isFirstResponder) [surface becomeFirstResponder];
}

void rc_caret(void *view, double x, double y, double w, double h) {
    RCSurface *surface = (__bridge RCSurface *)view;
    surface.editor.frame = CGRectMake(x, y, MAX(w, 1), MAX(h, 1));
}

@interface RCTextInput () <UIEditMenuInteractionDelegate>
@end
@implementation RCTextInput {
    BOOL _updating;
    BOOL _composing;
    UIEditMenuInteraction *_menu;
}
- (instancetype)initWithFrame:(CGRect)frame textContainer:(NSTextContainer *)container {
    if ((self = [super initWithFrame:frame textContainer:container])) {
        self.backgroundColor = self.textColor = self.tintColor = UIColor.clearColor;
        self.opaque = NO;
        self.scrollEnabled = NO;
        self.textContainerInset = UIEdgeInsetsZero;
        self.textContainer.lineFragmentPadding = 0;
        self.autocorrectionType = UITextAutocorrectionTypeNo;
        self.autocapitalizationType = UITextAutocapitalizationTypeNone;
        self.smartDashesType = UITextSmartDashesTypeNo;
        self.smartQuotesType = UITextSmartQuotesTypeNo;
        self.accessibilityIdentifier = @"Rechrom.Input";
        self.isAccessibilityElement = NO;
        _menu = [[UIEditMenuInteraction alloc] initWithDelegate:self];
        [self addInteraction:_menu];
    }
    return self;
}
- (BOOL)pointInside:(CGPoint)point withEvent:(UIEvent *)event { return NO; }
- (CGRect)firstRectForRange:(UITextRange *)range { return self.bounds; }
- (CGRect)caretRectForPosition:(UITextPosition *)position { return self.bounds; }

- (void)syncText:(NSString *)text selection:(NSRange)selection marked:(BOOL)marked {
    self.isAccessibilityElement = text != nil;
    if (!text) {
        [_menu dismissMenu];
        _updating = YES;
        [self resignFirstResponder];
        self.text = @"";
        _composing = NO;
        _updating = NO;
        return;
    }
    // An earlier edit can be acknowledged after UIKit started the next
    // preedit. Replacing marked text here would close its candidate window.
    if (!marked && !_composing && !self.markedTextRange) {
        _updating = YES;
        if (![self.text isEqualToString:text]) self.text = text;
        if (!NSEqualRanges(self.selectedRange, selection)) self.selectedRange = selection;
        _updating = NO;
    }
    if (!self.isFirstResponder) [self becomeFirstResponder];
}

- (void)updateMarked:(NSString *)value selection:(NSRange)selection {
    if (!_composing && value.length) {
        sendText(self.scene, RCCompositionStart, @"", NSMakeRange(0, 0));
        _composing = YES;
    }
    if (!_composing) return;
    if (selection.location == NSNotFound || NSMaxRange(selection) > value.length)
        selection = NSMakeRange(value.length, 0);
    if (!value.length) _composing = NO;
    sendText(self.scene, _composing ? RCCompositionUpdate : RCCompositionEnd, value, selection);
}
- (void)setMarkedText:(NSString *)text selectedRange:(NSRange)selection {
    if (_updating) { [super setMarkedText:text selectedRange:selection]; return; }
    _updating = YES;
    [super setMarkedText:text selectedRange:selection];
    _updating = NO;
    [self updateMarked:text ?: @"" selection:selection];
}
- (void)unmarkText {
    if (_updating) { [super unmarkText]; return; }
    NSString *value = self.markedTextRange ? [self textInRange:self.markedTextRange] : @"";
    _updating = YES;
    [super unmarkText];
    _updating = NO;
    if (_composing) {
        _composing = NO;
        sendText(self.scene, RCCompositionEnd, value, NSMakeRange(0, 0));
    }
}
- (void)insertText:(NSString *)text {
    if (_updating) { [super insertText:text]; return; }
    if (!_composing && ([text isEqualToString:@"\n"] || [text isEqualToString:@"\r"])) {
        command(self.scene, @"Enter", 0);
        return;
    }
    _updating = YES;
    [super insertText:text];
    _updating = NO;
    sendText(self.scene, _composing ? RCCompositionEnd : RCInsert, text, NSMakeRange(0, 0));
    _composing = NO;
}
// Some input methods commit by replacing the marked range directly.
// UITextView can also call this from insertText: or setMarkedText:. Only
// the outer edit is forwarded to the browser.
- (void)replaceRange:(UITextRange *)range withText:(NSString *)text {
    if (_updating) { [super replaceRange:range withText:text]; return; }
    UITextRange *marked = self.markedTextRange;
    BOOL committing = _composing && marked &&
        [self comparePosition:range.start toPosition:marked.start] == NSOrderedSame &&
        [self comparePosition:range.end toPosition:marked.end] == NSOrderedSame;
    _updating = YES;
    [super replaceRange:range withText:text];
    _updating = NO;
    if (_composing && !committing && self.markedTextRange) {
        NSString *value = [self textInRange:self.markedTextRange];
        [self updateMarked:value selection:NSMakeRange(value.length, 0)];
    } else if (_composing || text.length) {
        sendText(self.scene, _composing ? RCCompositionEnd : RCInsert, text, NSMakeRange(0, 0));
        _composing = NO;
    } else if (!range.isEmpty) {
        command(self.scene, @"Backspace", 0);
    }
}
- (void)deleteBackward {
    if (_updating) { [super deleteBackward]; return; }
    _updating = YES;
    [super deleteBackward];
    _updating = NO;
    if (_composing) {
        UITextRange *range = self.markedTextRange;
        NSString *value = range ? [self textInRange:range] : @"";
        [self updateMarked:value selection:NSMakeRange(value.length, 0)];
    } else {
        command(self.scene, @"Backspace", 0);
    }
}
- (void)copy:(id)sender { command(self.scene, @"c", 8); }
- (void)cut:(id)sender { command(self.scene, @"x", 8); }
- (void)paste:(id)sender { command(self.scene, @"v", 8); }
- (void)selectAll:(id)sender { command(self.scene, @"a", 8); }
- (void)showMenuAt:(CGPoint)point {
    [_menu presentEditMenuWithConfiguration:
        [UIEditMenuConfiguration configurationWithIdentifier:nil sourcePoint:point]];
}
- (UIMenu *)editMenuInteraction:(UIEditMenuInteraction *)interaction
        menuForConfiguration:(UIEditMenuConfiguration *)configuration
        suggestedActions:(NSArray<UIMenuElement *> *)actions {
    // Let UIKit localize the standard actions and route them to the responder.
    return [UIMenu menuWithChildren:actions];
}

@end

// UIPress events bubble to the surface when no text control has focus.
// Hardware navigation and accelerator keys must also work with the IME open.
static NSString *keyName(UIKey *key) {
    switch (key.keyCode) {
        case UIKeyboardHIDUsageKeyboardLeftArrow: return @"ArrowLeft";
        case UIKeyboardHIDUsageKeyboardRightArrow: return @"ArrowRight";
        case UIKeyboardHIDUsageKeyboardUpArrow: return @"ArrowUp";
        case UIKeyboardHIDUsageKeyboardDownArrow: return @"ArrowDown";
        case UIKeyboardHIDUsageKeyboardEscape: return @"Escape";
        case UIKeyboardHIDUsageKeyboardTab: return @"Tab";
        case UIKeyboardHIDUsageKeyboardReturnOrEnter: return @"Enter";
        case UIKeyboardHIDUsageKeyboardDeleteOrBackspace: return @"Backspace";
        case UIKeyboardHIDUsageKeyboardDeleteForward: return @"Delete";
        default: return key.charactersIgnoringModifiers;
    }
}

static NSSet<UIPress *> *routeKeys(RCScene *scene, BOOL editable, NSSet<UIPress *> *presses, BOOL down) {
    NSMutableSet *other = [NSMutableSet set];
    for (UIPress *press in presses) {
        UIKey *key = press.key;
        uint8_t flags = modifierBits(key.modifierFlags);
        atomic_store(&modifierState, flags);
        NSString *name = key ? keyName(key) : nil;
        // Printable input may start an IME session. Let UITextInput interpret
        // it first. Do not forward both the key and its committed character.
        if (!scene || !name.length || (editable && !(flags & (2 | 8)) &&
                ([name isEqualToString:key.charactersIgnoringModifiers] ||
                 [name isEqualToString:@"Backspace"] || [name isEqualToString:@"Enter"]))) {
            [other addObject:press];
            continue;
        }
        rc_key(scene, name.UTF8String, flags, (int32_t)key.keyCode, down, press.phase == UIPressPhaseChanged);
    }
    return other;
}

@implementation RCTextInput (HardwareKeys)
- (void)pressesBegan:(NSSet<UIPress *> *)presses withEvent:(UIPressesEvent *)event {
    NSSet *other = self.markedTextRange ? presses : routeKeys(self.scene, YES, presses, YES);
    if (other.count) [super pressesBegan:other withEvent:event];
}
- (void)pressesEnded:(NSSet<UIPress *> *)presses withEvent:(UIPressesEvent *)event {
    NSSet *other = self.markedTextRange ? presses : routeKeys(self.scene, YES, presses, NO);
    if (other.count) [super pressesEnded:other withEvent:event];
}
@end

@implementation RCSurface (HardwareKeys)
- (BOOL)canBecomeFirstResponder { return YES; }
- (void)pressesBegan:(NSSet<UIPress *> *)presses withEvent:(UIPressesEvent *)event {
    NSSet *other = routeKeys(self.scene, self.editor.isFirstResponder, presses, YES);
    if (other.count) [super pressesBegan:other withEvent:event];
}
- (void)pressesEnded:(NSSet<UIPress *> *)presses withEvent:(UIPressesEvent *)event {
    NSSet *other = routeKeys(self.scene, self.editor.isFirstResponder, presses, NO);
    if (other.count) [super pressesEnded:other withEvent:event];
}
@end

// ClipboardHost is synchronous on the document sequence. Only the UIKit
// operation crosses to the main queue. No engine callback runs from UIKit.
static void onMain(dispatch_block_t block) {
    if (NSThread.isMainThread) block();
    else dispatch_sync(dispatch_get_main_queue(), block);
}
bool rc_paste_read(void *out) {
    onMain(^{
        UIPasteboard *board = UIPasteboard.generalPasteboard;
        NSData *plain = [board.string dataUsingEncoding:NSUTF8StringEncoding];
        NSData *html = [board dataForPasteboardType:@"public.html"];
        if (plain.length) rc_paste_data(out, false, plain.bytes, plain.length);
        if (html.length) rc_paste_data(out, true, html.bytes, html.length);
    });
    return true;
}
bool rc_paste_write(const uint8_t *text, size_t len, const uint8_t *html, size_t htmlLen) {
    onMain(^{
        NSString *plain = [[NSString alloc] initWithBytes:text length:len encoding:NSUTF8StringEncoding];
        NSMutableDictionary *item = [@{@"public.utf8-plain-text":plain} mutableCopy];
        if (htmlLen) item[@"public.html"] = [NSData dataWithBytes:html length:htmlLen];
        UIPasteboard.generalPasteboard.items = @[item];
    });
    return true;
}
