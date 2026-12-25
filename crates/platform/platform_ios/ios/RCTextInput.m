#import "RCBridge.h"
#import <stdatomic.h>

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

// UIKit positions are UTF-16 offsets. Invalidate outstanding positions when
// the focused editable changes, even if the next document reuses its node ID.
@interface RCPosition : UITextPosition
@property(nonatomic) NSUInteger offset;
@property(nonatomic) uint64_t session;
@end
@implementation RCPosition
@end

@interface RCRange : UITextRange <NSCopying>
@property(nonatomic, strong) RCPosition *from;
@property(nonatomic, strong) RCPosition *to;
@end
@implementation RCRange
- (UITextPosition *)start { return self.from; }
- (UITextPosition *)end { return self.to; }
- (BOOL)isEmpty { return self.from.offset == self.to.offset; }
- (id)copyWithZone:(NSZone *)zone { return self; }
@end

static BOOL contains(NSRange outer, NSRange inner) {
    return outer.location != NSNotFound && inner.location >= outer.location &&
        NSMaxRange(inner) <= NSMaxRange(outer);
}
static BOOL backwards(UITextLayoutDirection direction) {
    return direction == UITextLayoutDirectionLeft || direction == UITextLayoutDirectionUp;
}

@interface RCTextInput () <UIEditMenuInteractionDelegate>
@property(nonatomic) CGRect caret;
- (void)syncText:(NSString *)text state:(RCTextState)state;
- (void)discardComposition;
@end

void rc_editable(const void *handle, const RCTextState *state, const uint16_t *text, size_t length) {
    RCTextInput *surface = rc_text_client(handle);
    NSString *value = state ? [[NSString alloc] initWithCharacters:text length:length] : nil;
    [surface syncText:value state:state ? *state : (RCTextState){0}];
}

void rc_caret(const void *handle, double x, double y, double w, double h) {
    RCTextInput *surface = rc_text_client(handle);
    surface.caret = h > 0 ? CGRectMake(x, y, MAX(w, 1), MAX(h, 1)) : CGRectZero;
}

void rc_cancel_composition(const void *handle) {
    [rc_text_client(handle) discardComposition];
}

@implementation RCTextInput {
    UIView *_emptyInputView;
    UITextInputStringTokenizer *_tokenizer;
    UIEditMenuInteraction *_menu;
    UIAccessibilityElement *_input;
    // The Page owns text and selection. UIKit needs synchronous answers
    // between an edit and its acknowledgement on the document thread.
    NSString *_text;
    NSRange _selection, _marked;
    RCTextState _state;
    uint64_t _session, _sequence, _pending;
    BOOL _syncing;
}
@synthesize inputDelegate = _inputDelegate, markedTextStyle = _markedTextStyle;

- (instancetype)initWithFrame:(CGRect)frame {
    if ((self = [super initWithFrame:frame])) {
        _marked = NSMakeRange(NSNotFound, 0);
        _tokenizer = [[UITextInputStringTokenizer alloc] initWithTextInput:self];
        _menu = [[UIEditMenuInteraction alloc] initWithDelegate:self];
        [self addInteraction:_menu];
        self.isAccessibilityElement = NO;
        _input = [[UIAccessibilityElement alloc] initWithAccessibilityContainer:self];
        _input.accessibilityIdentifier = @"Rechrom.Input";
        _input.accessibilityLabel = NSLocalizedString(@"Text input", nil);
    }
    return self;
}

// RenderWidgetUIView::inputView / onUpdateTextInputState:withBounds:.
// Keep hardware input on the rendering surface even with the keyboard hidden.
- (BOOL)canBecomeFirstResponder { return YES; }
- (UIView *)inputView {
    if (_text && !_state.hideKeyboard) return nil;
    if (!_emptyInputView) _emptyInputView = [UIView new];
    return _emptyInputView;
}
- (UIKeyboardType)keyboardType {
    switch (_state.keyboard) {
        case RCEmail: return UIKeyboardTypeEmailAddress;
        case RCURL: return UIKeyboardTypeURL;
        case RCTel: return UIKeyboardTypePhonePad;
        case RCNumeric: return UIKeyboardTypeNumberPad;
        case RCDecimal: return UIKeyboardTypeDecimalPad;
        case RCSearch: return UIKeyboardTypeWebSearch;
        default: return UIKeyboardTypeDefault;
    }
}
- (UIReturnKeyType)returnKeyType {
    switch (_state.action) {
        case RCDone: return UIReturnKeyDone;
        case RCGo: return UIReturnKeyGo;
        case RCNext: return UIReturnKeyNext;
        case RCFind: return UIReturnKeySearch;
        case RCSend: return UIReturnKeySend;
        default: return UIReturnKeyDefault;
    }
}
- (BOOL)isSecureTextEntry { return _state.secure; }
- (UITextAutocapitalizationType)autocapitalizationType { return UITextAutocapitalizationTypeNone; }
- (UITextAutocorrectionType)autocorrectionType { return UITextAutocorrectionTypeNo; }
- (UITextSmartDashesType)smartDashesType { return UITextSmartDashesTypeNo; }
- (UITextSmartQuotesType)smartQuotesType { return UITextSmartQuotesTypeNo; }

- (void)setCaret:(CGRect)rect {
    _caret = rect;
    _input.accessibilityFrameInContainerSpace = rect;
}

// Called just before replacing the editor. unmarkText would send a finish
// command to the newly focused field. syncText installs the new snapshot.
- (void)discardComposition {
    _pending = 0;
    _marked = NSMakeRange(NSNotFound, 0);
}

- (void)syncText:(NSString *)text state:(RCTextState)next {
    BOOL changed = (_text != nil) != (text != nil) || next.node != _state.node ||
        next.document[0] != _state.document[0] || next.document[1] != _state.document[1];
    // The Page keeps its last IME sequence across caret and script updates.
    // A late preedit must not replace a candidate even after its acknowledgement
    // cleared _pending. Equal sequences can still carry a new selection.
    if (!changed && (next.sequence < _state.sequence ||
                     (_pending && next.sequence != _pending))) return;
    _pending = 0;
    BOOL reload = changed || next.keyboard != _state.keyboard || next.action != _state.action ||
        next.secure != _state.secure || next.hideKeyboard != _state.hideKeyboard;
    NSRange selection = NSMakeRange(next.start, next.end - next.start);
    NSRange marked = next.markedEnd > next.markedStart
        ? NSMakeRange(next.markedStart, next.markedEnd - next.markedStart)
        : NSMakeRange(NSNotFound, 0);
    BOOL textChanged = changed || (text && ![_text isEqualToString:text]) || !NSEqualRanges(_marked, marked);
    BOOL selectionChanged = changed || !NSEqualRanges(_selection, selection);
    _syncing = YES;
    id<UITextInputDelegate> delegate = self.inputDelegate;
    if (textChanged) [delegate textWillChange:self];
    if (selectionChanged) [delegate selectionWillChange:self];
    if (changed) {
        ++_session;
        [_menu dismissMenu];
        self.accessibilityElements = text ? @[self.content, _input] : @[self.content];
    }
    _state = next;
    _text = text;
    _marked = marked;
    _selection = selection;
    // Only expose the value confirmed by the Page, never a tentative edit.
    _input.accessibilityValue = next.secure ? nil : text;
    // UIKit can send another edit synchronously from a didChange notification.
    // The snapshot is installed now. Keep blocking callbacks only when switching
    // editors, so the old keyboard cannot commit into the newly focused field.
    _syncing = changed;
    if (selectionChanged) [delegate selectionDidChange:self];
    if (textChanged) [delegate textDidChange:self];
    if (self.active && self.window) {
        if (!self.isFirstResponder) [self becomeFirstResponder];
        else if (reload) [self reloadInputViews];
    }
    _syncing = NO;
}

// UITextInput document queries use the same offset space as Blink's
// PlainTextRange. UIKit may ask for context synchronously inside one keystroke.
- (id<UITextInputTokenizer>)tokenizer { return _tokenizer; }
- (BOOL)hasText { return _text.length != 0; }
- (RCPosition *)positionAt:(NSUInteger)offset {
    RCPosition *position = [RCPosition new];
    position.session = _session;
    position.offset = offset;
    return position;
}
- (NSUInteger)offsetOf:(UITextPosition *)position {
    if (![position isKindOfClass:RCPosition.class]) return NSNotFound;
    RCPosition *p = (RCPosition *)position;
    return p.session == _session && p.offset <= _text.length ? p.offset : NSNotFound;
}
- (UITextRange *)rangeFor:(NSRange)span {
    if (span.location == NSNotFound) return nil;
    RCRange *range = [RCRange new];
    range.from = [self positionAt:span.location];
    range.to = [self positionAt:NSMaxRange(span)];
    return range;
}
- (NSRange)spanOf:(UITextRange *)range {
    NSUInteger start = [self offsetOf:range.start], end = [self offsetOf:range.end];
    if (end == NSNotFound || start > end) return NSMakeRange(NSNotFound, 0);
    return NSMakeRange(start, end - start);
}
- (UITextPosition *)beginningOfDocument { return [self positionAt:0]; }
- (UITextPosition *)endOfDocument { return [self positionAt:_text.length]; }
- (UITextRange *)selectedTextRange { return _text ? [self rangeFor:_selection] : nil; }
- (UITextRange *)markedTextRange { return [self rangeFor:_marked]; }
- (NSString *)textInRange:(UITextRange *)range {
    NSRange span = [self spanOf:range];
    return span.location == NSNotFound ? nil : [_text substringWithRange:span];
}
- (UITextRange *)textRangeFromPosition:(UITextPosition *)from toPosition:(UITextPosition *)to {
    NSUInteger a = [self offsetOf:from], b = [self offsetOf:to];
    if (a == NSNotFound || b == NSNotFound) return nil;
    return [self rangeFor:NSMakeRange(MIN(a, b), MAX(a, b) - MIN(a, b))];
}
- (UITextPosition *)positionFromPosition:(UITextPosition *)position offset:(NSInteger)delta {
    NSUInteger index = [self offsetOf:position];
    if (index == NSNotFound || delta < -(NSInteger)index || delta > (NSInteger)(_text.length - index))
        return nil;
    return [self positionAt:(NSUInteger)((NSInteger)index + delta)];
}
- (UITextPosition *)positionFromPosition:(UITextPosition *)position
                            inDirection:(UITextLayoutDirection)direction offset:(NSInteger)offset {
    if (offset == NSIntegerMin) return nil;
    return [self positionFromPosition:position offset:backwards(direction) ? -offset : offset];
}
- (NSInteger)offsetFromPosition:(UITextPosition *)from toPosition:(UITextPosition *)to {
    NSUInteger a = [self offsetOf:from], b = [self offsetOf:to];
    return a == NSNotFound || b == NSNotFound ? 0 : (NSInteger)b - (NSInteger)a;
}
- (NSComparisonResult)comparePosition:(UITextPosition *)a toPosition:(UITextPosition *)b {
    NSInteger delta = [self offsetFromPosition:a toPosition:b];
    return delta > 0 ? NSOrderedAscending : delta < 0 ? NSOrderedDescending : NSOrderedSame;
}
- (UITextPosition *)positionWithinRange:(UITextRange *)range
                   farthestInDirection:(UITextLayoutDirection)direction {
    return backwards(direction) ? range.start : range.end;
}
- (UITextRange *)characterRangeByExtendingPosition:(UITextPosition *)position
                                      inDirection:(UITextLayoutDirection)direction {
    NSUInteger index = [self offsetOf:position];
    if (index == NSNotFound) return nil;
    if (backwards(direction)) {
        if (!index) return nil;
        --index;
    }
    return index < _text.length ? [self rangeFor:[_text rangeOfComposedCharacterSequenceAtIndex:index]] : nil;
}
- (NSWritingDirection)baseWritingDirectionForPosition:(UITextPosition *)position
                                         inDirection:(UITextStorageDirection)direction {
    return NSWritingDirectionNatural;
}
- (void)setBaseWritingDirection:(NSWritingDirection)direction forRange:(UITextRange *)range {
    // Writing direction belongs to the document's style and editing commands.
}

// Page paints selection and performs touch hit testing. Anchor the system
// candidate UI at its reported caret, in the surface's own coordinates.
- (CGRect)firstRectForRange:(UITextRange *)range { return _caret; }
- (CGRect)caretRectForPosition:(UITextPosition *)position { return _caret; }
- (NSArray<UITextSelectionRect *> *)selectionRectsForRange:(UITextRange *)range { return @[]; }
- (UITextPosition *)closestPositionToPoint:(CGPoint)point { return self.selectedTextRange.end; }
- (UITextPosition *)closestPositionToPoint:(CGPoint)point withinRange:(UITextRange *)range {
    NSRange span = [self spanOf:range];
    if (span.location == NSNotFound) return nil;
    return [self positionAt:MAX(span.location, MIN(NSMaxRange(span), NSMaxRange(_selection)))];
}
- (UITextRange *)characterRangeAtPoint:(CGPoint)point {
    if (!CGRectContainsPoint(_caret, point)) return nil;
    return [self characterRangeByExtendingPosition:self.selectedTextRange.end
                                      inDirection:UITextLayoutDirectionRight];
}

// RenderWidgetUIView::setMarkedText / unmarkText / insertText. Send one
// typed edit per operation. The controller starts composition on the first
// nonempty update and owns beforeinput, composition events and undo.
- (void)send:(RCTextPhase)phase text:(NSString *)text range:(NSRange)range {
    NSUInteger length = text.length;
    NSMutableData *units = [NSMutableData dataWithLength:length * sizeof(unichar)];
    if (length) [text getCharacters:units.mutableBytes range:NSMakeRange(0, length)];
    _pending = ++_sequence;
    rc_text(self.scene, phase, _pending, units.bytes, length, range.location, NSMaxRange(range));
}
- (void)setSelectedTextRange:(UITextRange *)range {
    if (_syncing || !self.scene || !_text) return;
    NSRange span = [self spanOf:range];
    if (span.location == NSNotFound || NSEqualRanges(span, _selection)) return;
    if (_marked.length && !contains(_marked, span)) [self unmarkText];
    _selection = span;
    [self send:RCSelect text:@"" range:span];
}
- (void)setMarkedText:(NSString *)value selectedRange:(NSRange)selection {
    if (_syncing || !self.scene || !_text || (!value.length && !_marked.length)) return;
    value = value ?: @"";
    if (selection.location > value.length || selection.length > value.length - selection.location)
        selection = NSMakeRange(value.length, 0);
    NSRange previous = _marked.length ? _marked : _selection;
    NSRange absolute = NSMakeRange(previous.location + selection.location, selection.length);
    if (_marked.length && NSEqualRanges(absolute, _selection) &&
        [[_text substringWithRange:_marked] isEqualToString:value]) return;
    _text = [_text stringByReplacingCharactersInRange:previous withString:value];
    _selection = absolute;
    _marked = value.length ? NSMakeRange(previous.location, value.length) : NSMakeRange(NSNotFound, 0);
    // Empty ImeSetComposition cancels and removes the old preedit.
    [self send:RCCompositionUpdate text:value range:selection];
}
- (void)setAttributedMarkedText:(NSAttributedString *)text selectedRange:(NSRange)selection {
    [self setMarkedText:text.string selectedRange:selection];
}
- (void)unmarkText {
    if (_syncing || !self.scene || !_marked.length) return;
    // ImeFinishComposingText(false) keeps the current text, without inserting it again.
    _selection = NSMakeRange(NSMaxRange(_marked), 0);
    _marked = NSMakeRange(NSNotFound, 0);
    [self send:RCCompositionEnd text:@"" range:NSMakeRange(0, 0)];
}
- (void)commit:(NSString *)value replacing:(NSRange)span phase:(RCTextPhase)phase {
    _text = [_text stringByReplacingCharactersInRange:span withString:value];
    _selection = NSMakeRange(span.location + value.length, 0);
    _marked = NSMakeRange(NSNotFound, 0);
    [self send:phase text:value range:span];
}
- (void)insertText:(NSString *)text {
    if (_syncing || !self.scene || !_text || !text.length) return;
    // RenderWidgetUIView::shouldInsertCharacter / handleKeyEntry
    // (render_widget_host_view_ios_uiview.mm:629-695). UIKit can deliver
    // Return as text. While composing it belongs to the IME and must never
    // replace the marked range with a newline or submit the preedit.
    if ([text isEqualToString:@"\n"] || [text isEqualToString:@"\r"]) {
        if (_marked.length) [self unmarkText];
        else command(self.scene, @"Enter", 0);
        return;
    }
    [self commit:text replacing:_marked.length ? _marked : _selection phase:RCInsert];
}
- (void)insertText:(NSString *)text alternatives:(NSArray<NSString *> *)alternatives
        style:(UITextAlternativeStyle)style {
    [self insertText:text];
}
// Like setAttributedMarkedText: (render_widget_host_view_ios_uiview.mm:1003-1006),
// forward the string to the same plain-text editor for the final edit.
- (void)insertAttributedText:(NSAttributedString *)text {
    [self insertText:text.string];
}
- (void)replaceRange:(UITextRange *)range withAttributedText:(NSAttributedString *)text {
    [self replaceRange:range withText:text.string];
}
- (void)replaceRange:(UITextRange *)range withText:(NSString *)text {
    if (_syncing || !self.scene || !_text) return;
    NSRange span = [self spanOf:range];
    if (span.location == NSNotFound || (!span.length && !text.length)) return;
    if (_marked.length && contains(_marked, span)) {
        if (NSEqualRanges(_marked, span)) {
            if (text.length) [self commit:text replacing:span phase:RCInsert];
            else [self setMarkedText:nil selectedRange:NSMakeRange(0, 0)];
            return;
        }
        NSString *preedit = [_text substringWithRange:_marked];
        NSRange relative = NSMakeRange(span.location - _marked.location, span.length);
        if (relative.location == 0 && relative.length && text.length) {
            // A partial candidate commits the prefix. Further composition
            // updates, including cancellation, must affect only the suffix.
            NSString *suffix = [preedit substringFromIndex:relative.length];
            [self commit:text replacing:_marked phase:RCInsert];
            [self setMarkedText:suffix selectedRange:NSMakeRange(suffix.length, 0)];
        } else {
            [self setMarkedText:[preedit stringByReplacingCharactersInRange:relative withString:text]
                  selectedRange:NSMakeRange(relative.location + text.length, 0)];
        }
        return;
    }
    if (_marked.length) [self unmarkText];
    [self commit:text replacing:span phase:RCReplace];
}
- (void)deleteBackward {
    if (_syncing || !self.scene || !_text) return;
    if (_marked.length) {
        NSRange span = _selection;
        if (!span.length && span.location)
            span = [_text rangeOfComposedCharacterSequenceAtIndex:span.location - 1];
        [self replaceRange:[self rangeFor:span] withText:@""];
        return;
    }
    // A Backspace key can be canceled without a text state change. Leave
    // deletion to the editor and use its resulting selection and value.
    command(self.scene, @"Backspace", 0);
}
- (BOOL)canPerformAction:(SEL)action withSender:(id)sender {
    if (action == @selector(copy:) || action == @selector(cut:))
        return !_state.secure && _selection.length != 0;
    if (action == @selector(paste:)) return _text && UIPasteboard.generalPasteboard.hasStrings;
    if (action == @selector(selectAll:)) return self.hasText && _selection.length != _text.length;
    return [super canPerformAction:action withSender:sender];
}
- (void)copy:(id)sender { command(self.scene, @"c", 8); }
- (void)cut:(id)sender { command(self.scene, @"x", 8); }
- (void)paste:(id)sender { command(self.scene, @"v", 8); }
- (void)selectAll:(id)sender { command(self.scene, @"a", 8); }
- (void)showMenuAt:(CGPoint)point {
    if (!_text || !self.isFirstResponder) return;
    [_menu presentEditMenuWithConfiguration:
        [UIEditMenuConfiguration configurationWithIdentifier:nil sourcePoint:point]];
}
- (UIMenu *)editMenuInteraction:(UIEditMenuInteraction *)interaction
        menuForConfiguration:(UIEditMenuConfiguration *)configuration
        suggestedActions:(NSArray<UIMenuElement *> *)actions {
    // Let UIKit localize the standard actions and route them to the responder.
    return [UIMenu menuWithChildren:actions];
}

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

- (void)pressesBegan:(NSSet<UIPress *> *)presses withEvent:(UIPressesEvent *)event {
    NSSet *other = _marked.length ? presses : routeKeys(self.scene, _text != nil, presses, YES);
    if (other.count) [super pressesBegan:other withEvent:event];
}
- (void)pressesEnded:(NSSet<UIPress *> *)presses withEvent:(UIPressesEvent *)event {
    NSSet *other = _marked.length ? presses : routeKeys(self.scene, _text != nil, presses, NO);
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
