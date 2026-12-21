#define GL_SILENCE_DEPRECATION
#import <AppKit/AppKit.h>
#import <Carbon/Carbon.h>
#include <sys/resource.h>
#import <ImageIO/ImageIO.h>
#import <UniformTypeIdentifiers/UniformTypeIdentifiers.h>
#import <CoreServices/CoreServices.h>
#import <OpenGL/OpenGL.h>

// Values crossing the language boundary are copied. A NULL error means success.
static char *copyText(NSString *text) {
    return strdup((text ?: @"Unknown macOS error").UTF8String);
}
static char *json(id value) {
    NSData *data = [NSJSONSerialization dataWithJSONObject:value options:0 error:nil];
    return copyText([[NSString alloc] initWithData:data encoding:NSUTF8StringEncoding]);
}
void wr_free(void *ptr) { free(ptr); }
size_t wr_peak_memory(void) {
    struct rusage usage;
    return getrusage(RUSAGE_SELF, &usage)==0 ? (size_t)usage.ru_maxrss : 0;
}

static CGDirectDisplayID displayID(NSScreen *screen) {
    return [screen.deviceDescription[@"NSScreenNumber"] unsignedIntValue];
}
static NSString *identifier(NSScreen *screen) {
    CFUUIDRef uuid = CGDisplayCreateUUIDFromDisplayID(displayID(screen));
    if (!uuid) return [NSString stringWithFormat:@"display-%u", displayID(screen)];
    NSString *key = CFBridgingRelease(CFUUIDCreateString(NULL,uuid));
    CFRelease(uuid);
    return key;
}

static NSDictionary *modeInfo(CGDisplayModeRef mode) {
    return @{@"width":@(CGDisplayModeGetWidth(mode)), @"height":@(CGDisplayModeGetHeight(mode)),
        @"pixels":@[@(CGDisplayModeGetPixelWidth(mode)), @(CGDisplayModeGetPixelHeight(mode))],
        @"millihz":@(llround(CGDisplayModeGetRefreshRate(mode)*1000))};
}
static NSArray *desktopModes(CGDirectDisplayID display) {
    NSDictionary *options = @{(__bridge NSString *)kCGDisplayShowDuplicateLowResolutionModes:@YES};
    return CFBridgingRelease(CGDisplayCopyAllDisplayModes(display,(__bridge CFDictionaryRef)options)) ?: @[];
}

char *wr_displays(void) {
    @autoreleasepool {
        NSMutableArray *items = [NSMutableArray array];
        for (NSScreen *screen in NSScreen.screens) {
            CGDirectDisplayID display = displayID(screen);
            NSRect frame = screen.frame;
            CGFloat w = frame.size.width, h = frame.size.height;
            CGDisplayModeRef mode = CGDisplayCopyDisplayMode(display);
            size_t pw = mode ? CGDisplayModeGetPixelWidth(mode) : w*screen.backingScaleFactor;
            size_t ph = mode ? CGDisplayModeGetPixelHeight(mode) : h*screen.backingScaleFactor;
            NSMutableArray *modes = [NSMutableArray array];
            for (id item in desktopModes(display)) {
                CGDisplayModeRef candidate = (__bridge CGDisplayModeRef)item;
                if (CGDisplayModeIsUsableForDesktopGUI(candidate)) [modes addObject:modeInfo(candidate)];
            }
            NSDictionary *current = mode ? modeInfo(mode) : @{@"width":@(w),@"height":@(h),@"millihz":@0};
            [modes addObject:current];
            if (mode) CGDisplayModeRelease(mode);
            if ((pw < ph) != (w < h)) { size_t tmp = pw; pw = ph; ph = tmp; }
            NSURL *wall = [NSWorkspace.sharedWorkspace desktopImageURLForScreen:screen];
            [items addObject:@{@"key":identifier(screen), @"name":screen.localizedName,
                @"x":@(CGDisplayBounds(display).origin.x), @"y":@(CGDisplayBounds(display).origin.y), @"w":@(w), @"h":@(h),
                @"caps":@{@"current":current,@"modes":modes,@"rotation":@((int)CGDisplayRotation(display)),@"scale":@(screen.backingScaleFactor*100)},
                @"width":@(pw), @"height":@(ph), @"builtin":@((BOOL)CGDisplayIsBuiltin(display)),
                @"desktop":wall.path ?: @""}];
        }
        return json(items);
    }
}

char *wr_set(const char *key, const char *file) {
    @autoreleasepool {
        for (NSScreen *screen in NSScreen.screens) {
            if (![identifier(screen) isEqualToString:@(key)]) continue;
            NSError *error = nil;
            NSDictionary *options = [NSWorkspace.sharedWorkspace desktopImageOptionsForScreen:screen] ?: @{
                NSWorkspaceDesktopImageScalingKey:@(NSImageScaleProportionallyUpOrDown),
                NSWorkspaceDesktopImageAllowClippingKey:@YES
            };
            BOOL ok = [NSWorkspace.sharedWorkspace setDesktopImageURL:[NSURL fileURLWithPath:@(file)]
                forScreen:screen options:options error:&error];
            return ok ? NULL : copyText(error.localizedDescription);
        }
        return copyText(@"Display disconnected.");
    }
}

static NSScreen *wallScreen(const char *key) {
    for (NSScreen *screen in NSScreen.screens)
        if ([identifier(screen) isEqualToString:@(key)]) return screen;
    return nil;
}

int wr_fit(const char *key) {
    NSScreen *screen = wallScreen(key);
    if (!screen) return -1;
    NSDictionary *opts = [NSWorkspace.sharedWorkspace desktopImageOptionsForScreen:screen];
    if (!opts) return 0;
    switch ([opts[NSWorkspaceDesktopImageScalingKey] integerValue]) {
        case NSImageScaleAxesIndependently: return 2;
        case NSImageScaleNone: return 3;
        default: return [opts[NSWorkspaceDesktopImageAllowClippingKey] boolValue] ? 0 : 1;
    }
}

char *wr_change_fit(const char *key, int fit) {
    NSScreen *screen = wallScreen(key);
    if (!screen) return copyText(@"Display disconnected.");
    NSWorkspace *workspace = NSWorkspace.sharedWorkspace;
    NSURL *url = [workspace desktopImageURLForScreen:screen];
    if (!url) return copyText(@"Choose an image first.");
    NSMutableDictionary *opts = [[workspace desktopImageOptionsForScreen:screen] mutableCopy] ?: [NSMutableDictionary dictionary];
    opts[NSWorkspaceDesktopImageScalingKey] = @(fit == 2 ? NSImageScaleAxesIndependently :
        fit == 3 ? NSImageScaleNone : NSImageScaleProportionallyUpOrDown);
    opts[NSWorkspaceDesktopImageAllowClippingKey] = @(fit == 0);
    NSError *error = nil;
    return [workspace setDesktopImageURL:url forScreen:screen options:opts error:&error] ?
        NULL : copyText(error.localizedDescription);
}

bool wr_animations_enabled(void) {
    return !NSWorkspace.sharedWorkspace.accessibilityDisplayShouldReduceMotion;
}

@interface WallpaperCover : NSView
@property(nonatomic,strong) NSImage *photo;
@property(nonatomic,strong) NSBezierPath *clip;
@property(nonatomic,strong) NSColor *fillColor;
@property(nonatomic) int fit;
@end

@implementation WallpaperCover
- (void)drawRect:(NSRect)dirty {
    NSRect bounds = self.bounds;
    NSRectFillUsingOperation(bounds, NSCompositingOperationClear);
    [self.clip addClip];
    [self.fillColor setFill];
    NSRectFill(bounds);
    NSSize size = self.photo.size;
    if (size.width <= 0 || size.height <= 0) return;
    CGFloat sx = bounds.size.width / size.width, sy = bounds.size.height / size.height;
    CGFloat scale = self.fit == 0 ? MAX(sx,sy) : self.fit == 1 ? MIN(sx,sy) : 1;
    if (self.fit != 2) {
        size.width *= scale;
        size.height *= scale;
        bounds = NSMakeRect(NSMidX(bounds)-size.width/2, NSMidY(bounds)-size.height/2, size.width, size.height);
    }
    [self.photo drawInRect:bounds];
}
@end

void wr_cover_show(void *ptr, void *below) {
    NSWindow *win = (__bridge NSWindow *)ptr;
    NSWindow *upper = (__bridge NSWindow *)below;
    if (upper) [win orderWindow:NSWindowBelow relativeTo:upper.windowNumber];
    else [win orderFront:nil];
    [win display];
}

void *wr_cover(const char *key, const char *path, void *below) {
    NSScreen *screen = wallScreen(key);
    if (!screen) return NULL;
    NSURL *url = [NSWorkspace.sharedWorkspace desktopImageURLForScreen:screen];
    NSImage *photo = nil;
    if (path) {
        if (below) url = [NSURL fileURLWithPath:@(path)];
        else if (![url.path isEqualToString:@(path)]) return NULL;
        photo = [[NSImage alloc] initWithContentsOfURL:url];
        if (!photo.isValid) return NULL;
    }
    NSWindow *win = [[NSWindow alloc] initWithContentRect:screen.frame styleMask:NSWindowStyleMaskBorderless
        backing:NSBackingStoreBuffered defer:NO];
    win.releasedWhenClosed = NO;
    win.level = CGWindowLevelForKey(kCGDesktopWindowLevelKey)+1;
    win.ignoresMouseEvents = YES;
    win.hasShadow = NO;
    win.opaque = NO;
    win.backgroundColor = NSColor.clearColor;
    win.collectionBehavior = NSWindowCollectionBehaviorStationary | NSWindowCollectionBehaviorIgnoresCycle;
    WallpaperCover *view = [[WallpaperCover alloc] initWithFrame:win.contentView.bounds];
    view.photo = photo;
    view.fit = wr_fit(key);
    NSDictionary *opts = [NSWorkspace.sharedWorkspace desktopImageOptionsForScreen:screen];
    view.fillColor = opts[NSWorkspaceDesktopImageFillColorKey] ?: NSColor.blackColor;
    win.contentView = view;
    if (path) wr_cover_show((__bridge void *)win, below);
    return (__bridge_retained void *)win;
}

void wr_cover_frame(void *ptr, float alpha, const float *points, const int *counts, size_t len) {
    NSWindow *win = (__bridge NSWindow *)ptr;
    win.alphaValue = alpha;
    WallpaperCover *view = (WallpaperCover *)win.contentView;
    if (!len && !view.clip) return;
    NSBezierPath *clip = len ? [NSBezierPath bezierPath] : nil;
    clip.windingRule = NSWindingRuleEvenOdd;
    for (size_t i=0; i<len; ++i) {
        for (int j=0; j<counts[i]; ++j, points+=2) {
            NSPoint p = NSMakePoint(points[0]*view.bounds.size.width,(1-points[1])*view.bounds.size.height);
            if (j==0) [clip moveToPoint:p]; else [clip lineToPoint:p];
        }
        [clip closePath];
    }
    view.clip = clip;
    [view display];
}

bool wr_cards(void *ptr, const uint8_t *pixels, uint32_t w, uint32_t h, int fit) {
    @autoreleasepool {
        NSWindow *win = (__bridge NSWindow *)ptr;
        WallpaperCover *view = (WallpaperCover *)win.contentView;
        NSBitmapImageRep *rep = [[NSBitmapImageRep alloc] initWithBitmapDataPlanes:NULL
            pixelsWide:w pixelsHigh:h bitsPerSample:8 samplesPerPixel:4 hasAlpha:YES isPlanar:NO
            colorSpaceName:NSDeviceRGBColorSpace bytesPerRow:4*w bitsPerPixel:32];
        if (!rep.bitmapData) return false;
        memcpy(rep.bitmapData,pixels,(size_t)4*w*h);
        NSImage *photo = [[NSImage alloc] initWithSize:NSMakeSize(w,h)];
        [photo addRepresentation:rep];
        view.photo = photo;
        view.fit = fit;
        [view display];
        return true;
    }
}

void wr_cover_drop(void *ptr) {
    NSWindow *win = (__bridge_transfer NSWindow *)ptr;
    [win orderOut:nil];
    [win close];
}

char *wr_pick(bool folders, bool multiple) {
    @autoreleasepool {
        NSOpenPanel *panel = [NSOpenPanel openPanel];
        panel.canChooseDirectories = folders;
        panel.canChooseFiles = !folders;
        panel.allowsMultipleSelection = multiple;
        panel.prompt = folders ? (multiple ? @"Add folders" : @"Use folder") : @"Use wallpaper";
        if (!folders) panel.allowedContentTypes = @[UTTypeJPEG, UTTypePNG, UTTypeHEIC,
            UTTypeTIFF, UTTypeBMP, UTTypeWebP, UTTypeHEIF, UTTypeMovie, UTTypeVideo];
        if ([panel runModal] != NSModalResponseOK) return json(@[]);
        return json([panel.URLs valueForKey:@"path"]);
    }
}

static CGImageSourceRef openImage(const char *path) {
    return CGImageSourceCreateWithURL((__bridge CFURLRef)[NSURL fileURLWithPath:@(path)],
        (__bridge CFDictionaryRef)@{(__bridge NSString *)kCGImageSourceShouldCache:@NO});
}
bool wr_dimensions(const char *path, uint32_t *width, uint32_t *height) {
    @autoreleasepool {
        CGImageSourceRef src = openImage(path);
        if (!src) return false;
        NSDictionary *info = CFBridgingRelease(CGImageSourceCopyPropertiesAtIndex(src,0,NULL));
        CFRelease(src);
        uint32_t w = [info[(__bridge NSString *)kCGImagePropertyPixelWidth] unsignedIntValue];
        uint32_t h = [info[(__bridge NSString *)kCGImagePropertyPixelHeight] unsignedIntValue];
        int angle = [info[(__bridge NSString *)kCGImagePropertyOrientation] intValue];
        bool swap = angle >= 5 && angle <= 8;
        *width = swap ? h : w;
        *height = swap ? w : h;
        return w > 0 && h > 0;
    }
}

// ImageIO reads orientation and creates a bounded preview without retaining an original.
uint8_t *wr_thumb(const char *path, uint32_t limit, uint32_t *width, uint32_t *height) {
    @autoreleasepool {
        CGImageSourceRef src = openImage(path);
        if (!src) return NULL;
        NSDictionary *options = @{(__bridge NSString *)kCGImageSourceCreateThumbnailFromImageAlways:@YES,
            (__bridge NSString *)kCGImageSourceCreateThumbnailWithTransform:@YES,
            (__bridge NSString *)kCGImageSourceThumbnailMaxPixelSize:@(limit)};
        CGImageRef thumb = CGImageSourceCreateThumbnailAtIndex(src,0,(__bridge CFDictionaryRef)options);
        CFRelease(src);
        if (!thumb) return NULL;
        size_t w = CGImageGetWidth(thumb), h = CGImageGetHeight(thumb);
        if (w==0 || h==0 || w>limit || h>limit) { CGImageRelease(thumb); return NULL; }
        uint8_t *bytes = calloc(w*h,4);
        CGColorSpaceRef space = CGColorSpaceCreateWithName(kCGColorSpaceSRGB);
        CGContextRef context = bytes ? CGBitmapContextCreate(bytes,w,h,8,w*4,space,
            kCGImageAlphaPremultipliedLast | kCGBitmapByteOrder32Big) : NULL;
        if (context) {
            CGContextDrawImage(context,CGRectMake(0,0,w,h),thumb);
            *width = (uint32_t)w; *height = (uint32_t)h;
            CGContextRelease(context);
        } else { free(bytes); bytes = NULL; }
        CGColorSpaceRelease(space);
        CGImageRelease(thumb);
        return bytes;
    }
}
bool wr_gpu(void) {
    CGLPixelFormatAttribute attrs[] = {kCGLPFAAccelerated, kCGLPFAAllowOfflineRenderers,
        kCGLPFAOpenGLProfile, (CGLPixelFormatAttribute)kCGLOGLPVersion_3_2_Core, 0};
    CGLPixelFormatObj format = NULL;
    GLint count = 0;
    if (CGLChoosePixelFormat(attrs,&format,&count) != kCGLNoError || !format) return false;
    CGLContextObj context = NULL;
    bool success = CGLCreateContext(format,NULL,&context) == kCGLNoError && context != NULL;
    if (context) CGLReleaseContext(context);
    CGLReleasePixelFormat(format);
    return success;
}

static NSURL *agentURL(void) {
    return [NSURL fileURLWithPath:[NSHomeDirectory() stringByAppendingPathComponent:
        @"Library/LaunchAgents/io.github.prem-tomar.wallrelay.plist"]];
}
bool wr_login_enabled(void) {
    @autoreleasepool {
        NSDictionary *job = [NSDictionary dictionaryWithContentsOfURL:agentURL() error:nil];
        return [job[@"ProgramArguments"] isEqual:@[NSBundle.mainBundle.executablePath, @"--background"]];
    }
}
char *wr_login(bool enable) {
    @autoreleasepool {
        NSFileManager *fm = NSFileManager.defaultManager;
        NSURL *url = agentURL();
        NSError *err = nil;
        if (enable) {
            if (![fm createDirectoryAtURL:url.URLByDeletingLastPathComponent withIntermediateDirectories:YES
                attributes:nil error:&err]) return copyText(err.localizedDescription);
            NSDictionary *job = @{@"Label":@"io.github.prem-tomar.wallrelay",
                @"ProgramArguments":@[NSBundle.mainBundle.executablePath, @"--background"],
                @"RunAtLoad":@YES, @"LimitLoadToSessionType":@"Aqua"};
            if (![job writeToURL:url error:&err]) return copyText(err.localizedDescription);
        } else if ([fm fileExistsAtPath:url.path] && ![fm removeItemAtURL:url error:&err]) {
            return copyText(err.localizedDescription);
        }
        return NULL;
    }
}

extern void wr_event(int event);
static NSString *const reopenNotification = @"io.github.prem-tomar.wallrelay.open";
void wr_reopen(void) {
    @autoreleasepool {
        [NSDistributedNotificationCenter.defaultCenter postNotificationName:reopenNotification
            object:nil userInfo:nil deliverImmediately:YES];
    }
}
void wr_background(void) {
    [NSApp setActivationPolicy:NSApplicationActivationPolicyAccessory];
}
void wr_activate(void) {
    [NSApp setActivationPolicy:NSApplicationActivationPolicyRegular];
    [NSApp activateIgnoringOtherApps:YES];
    for (NSWindow *win in NSApp.windows) {
        if (![win.title isEqual:@"WallRelay"]) continue;
        NSWindowCollectionBehavior behavior = win.collectionBehavior;
        behavior &= ~(NSWindowCollectionBehaviorFullScreenPrimary | NSWindowCollectionBehaviorFullScreenAuxiliary);
        win.collectionBehavior = behavior | NSWindowCollectionBehaviorFullScreenNone;
        [win makeKeyAndOrderFront:nil];
    }
}
@interface WRMenu : NSObject <NSApplicationDelegate>
@property(strong) NSStatusItem *item;
@end
@implementation WRMenu
- (BOOL)applicationShouldHandleReopen:(NSApplication *)app hasVisibleWindows:(BOOL)visible {
    wr_event(1);
    return NO;
}
- (void)command:(NSMenuItem *)sender { wr_event((int)sender.tag); }
- (void)open:(NSNotification *)note { wr_event(1); }
- (void)sleeping:(NSNotification *)note { wr_event(11); }
- (void)changed:(NSNotification *)note { wr_event(5); }
- (void)appearance:(NSNotification *)note { wr_event(7); }
@end
static WRMenu *owner;

void wr_install(bool sandboxed) {
    @autoreleasepool {
        owner = [WRMenu new];
        if (!NSApplication.sharedApplication.delegate) NSApp.delegate = owner;
        owner.item = [NSStatusBar.systemStatusBar statusItemWithLength:NSSquareStatusItemLength];
        NSImage *image = [NSImage imageWithSystemSymbolName:@"photo.on.rectangle" accessibilityDescription:@"WallRelay"];
        if (image) { image.template = YES; owner.item.button.image = image; }
        else owner.item.button.title = @"W";
        owner.item.button.toolTip = @"WallRelay";
        NSMenu *menu = [NSMenu new];
        int tag=0;
        for (NSString *title in @[@"Open WallRelay…", @"Next slideshow wallpaper", @"Pause slideshows and videos", @"Quit WallRelay"]) {
            tag++;
            if (tag==2 || tag==4) [menu addItem:NSMenuItem.separatorItem];
            NSMenuItem *item = [menu addItemWithTitle:title action:@selector(command:) keyEquivalent:@""];
            item.target = owner; item.tag = tag;
        }
        menu.autoenablesItems = NO;
        [menu itemWithTag:2].enabled = NO;
        [menu itemWithTag:3].enabled = NO;
        owner.item.menu = menu;
        [NSNotificationCenter.defaultCenter addObserver:owner selector:@selector(changed:)
            name:NSApplicationDidChangeScreenParametersNotification object:nil];
        [NSWorkspace.sharedWorkspace.notificationCenter addObserver:owner selector:@selector(changed:)
            name:NSWorkspaceDidWakeNotification object:nil];
        [NSWorkspace.sharedWorkspace.notificationCenter addObserver:owner selector:@selector(sleeping:)
            name:NSWorkspaceWillSleepNotification object:nil];
        [NSDistributedNotificationCenter.defaultCenter addObserver:owner selector:@selector(appearance:)
            name:@"AppleInterfaceThemeChangedNotification" object:nil];
        if (!sandboxed) [NSDistributedNotificationCenter.defaultCenter addObserver:owner selector:@selector(open:)
            name:reopenNotification object:nil];
    }
}
void wr_update_menu(bool paused, bool enabled) {
    NSMenu *menu=owner.item.menu;
    menu.autoenablesItems=NO;
    [menu itemWithTag:2].enabled=enabled;
    [menu itemWithTag:3].enabled=enabled;
    [menu itemWithTag:3].title=paused ? @"Resume slideshows and videos" : @"Pause slideshows and videos";
}
bool wr_dark(void) {
    return [[NSApp.effectiveAppearance bestMatchFromAppearancesWithNames:
        @[NSAppearanceNameAqua,NSAppearanceNameDarkAqua]] isEqual:NSAppearanceNameDarkAqua];
}

static FSEventStreamRef stream;
static void fsChanges(ConstFSEventStreamRef s, void *ctx, size_t n, void *paths,
                      const FSEventStreamEventFlags flags[], const FSEventStreamEventId ids[]) {
    wr_event(6);
}
void wr_watch(const char *list) {
    @autoreleasepool {
        if (stream) {
            FSEventStreamStop(stream);
            FSEventStreamInvalidate(stream);
            FSEventStreamRelease(stream);
            stream = NULL;
        }
        NSArray *folders = [NSJSONSerialization JSONObjectWithData:[@(list) dataUsingEncoding:NSUTF8StringEncoding]
            options:0 error:nil];
        if (!folders.count) return;
        stream=FSEventStreamCreate(NULL,fsChanges,NULL,(__bridge CFArrayRef)folders,
            kFSEventStreamEventIdSinceNow,0.8,kFSEventStreamCreateFlagWatchRoot);
        if (stream) {
            FSEventStreamSetDispatchQueue(stream,dispatch_get_main_queue());
            FSEventStreamStart(stream);
        }
    }
}

// Core Graphics transactions are applied to this session until the user confirms.
char *wr_change(const char *layout, bool persist) {
    @autoreleasepool {
        NSDictionary *draft = [NSJSONSerialization JSONObjectWithData:[@(layout) dataUsingEncoding:NSUTF8StringEncoding] options:0 error:nil];
        NSArray *screens = NSScreen.screens;
        if (draft.count != screens.count) return copyText(@"Display set changed.");
        CGDisplayConfigRef config = NULL;
        if (CGBeginDisplayConfiguration(&config) != kCGErrorSuccess) return copyText(@"Cannot start display configuration.");
        for (NSScreen *screen in screens) {
            CGDirectDisplayID display = displayID(screen);
            NSDictionary *p = draft[identifier(screen)];
            if (!p || [p[@"rotation"] intValue] != (int)CGDisplayRotation(display) || p[@"mirror"] != NSNull.null) {
                CGCancelDisplayConfiguration(config);
                return copyText(@"Change mirroring or rotation in macOS Display Settings.");
            }
            CGDisplayModeRef current = CGDisplayCopyDisplayMode(display);
            BOOL matched = current && [modeInfo(current) isEqual:p[@"mode"]];
            if (current) CGDisplayModeRelease(current);
            if (!matched) {
                for (id item in desktopModes(display)) {
                    CGDisplayModeRef candidate = (__bridge CGDisplayModeRef)item;
                    if (CGDisplayModeIsUsableForDesktopGUI(candidate) && [modeInfo(candidate) isEqual:p[@"mode"]]) {
                        matched = CGConfigureDisplayWithDisplayMode(config,display,candidate,NULL)==kCGErrorSuccess;
                        break;
                    }
                }
            }
            if (!matched || CGConfigureDisplayOrigin(config,display,[p[@"x"] intValue],[p[@"y"] intValue]) != kCGErrorSuccess) {
                CGCancelDisplayConfiguration(config);
                return copyText(@"Unsupported mode or position.");
            }
        }
        CGError err = CGCompleteDisplayConfiguration(config,persist ? kCGConfigurePermanently : kCGConfigureForSession);
        return err==kCGErrorSuccess ? NULL : copyText(@"macOS rejected this display configuration.");
    }
}

static NSMutableArray<NSPanel *> *numbers;
void wr_identify(bool show) {
    for (NSPanel *panel in numbers) [panel orderOut:nil];
    numbers = nil;
    if (!show) return;
    numbers = [NSMutableArray array];
    for (NSScreen *screen in NSScreen.screens) {
        NSRect f = screen.frame;
        NSPanel *panel = [[NSPanel alloc] initWithContentRect:NSMakeRect(NSMinX(f)+36,NSMaxY(f)-160,150,112)
            styleMask:NSWindowStyleMaskBorderless|NSWindowStyleMaskNonactivatingPanel backing:NSBackingStoreBuffered defer:NO];
        panel.level = NSFloatingWindowLevel;
        panel.ignoresMouseEvents = YES;
        NSTextField *label = [NSTextField labelWithString:@(numbers.count+1).stringValue];
        label.alignment = NSTextAlignmentCenter;
        label.font = [NSFont boldSystemFontOfSize:82];
        label.frame = panel.contentView.bounds;
        [panel.contentView addSubview:label];
        [numbers addObject:panel];
        [panel orderFrontRegardless];
    }
}
bool wr_escape(void) { return CGEventSourceKeyState(kCGEventSourceStateCombinedSessionState,53); }

static OSStatus handleShortcut(EventHandlerCallRef next, EventRef event, void *context) {
    EventHotKeyID shortcut;
    if (GetEventParameter(event, kEventParamDirectObject, typeEventHotKeyID, NULL,
        sizeof(shortcut), NULL, &shortcut) != noErr || shortcut.signature != 'WRel')
        return eventNotHandledErr;
    wr_event((int)shortcut.id);
    return noErr;
}
void *wr_hotkey(int ident, unsigned modifier, unsigned char key) {
    static EventHandlerRef handler;
    static const UInt32 modifiers[] = {controlKey|optionKey, controlKey|shiftKey,
        optionKey|shiftKey, controlKey|shiftKey|optionKey};
    static const UInt32 codes[] = {0,11,8,2,14,3,5,4,34,38,40,37,46,45,31,35,12,15,1,17,32,9,13,7,16,6,
        29,18,19,20,21,23,22,26,28,25};
    const char *keys="ABCDEFGHIJKLMNOPQRSTUVWXYZ0123456789";
    const char *at=strchr(keys,key);
    if (!key || !at || modifier>=4) return NULL;
    if (!handler) {
        EventTypeSpec type={kEventClassKeyboard,kEventHotKeyPressed};
        if (InstallApplicationEventHandler(handleShortcut,1,&type,NULL,&handler)!=noErr) return NULL;
    }
    EventHotKeyRef token=NULL;
    EventHotKeyID hotkey={'WRel',(UInt32)ident};
    if (RegisterEventHotKey(codes[at-keys],modifiers[modifier],hotkey,GetApplicationEventTarget(),0,&token)!=noErr)
        return NULL;
    return token;
}
void wr_unbind(void *token) { UnregisterEventHotKey((EventHotKeyRef)token); }
