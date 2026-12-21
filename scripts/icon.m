#import <AppKit/AppKit.h>

int main(int argc, const char **argv) {
    @autoreleasepool {
        if (argc != 3) return 1;
        NSImage *logo = [[NSImage alloc] initWithContentsOfFile:@(argv[1])];
        if (!logo) return 2;
        for (NSNumber *size in @[@16, @32, @128, @256, @512]) {
            for (int scale = 1; scale <= 2; scale++) {
                int n = size.intValue * scale;
                NSBitmapImageRep *bitmap = [[NSBitmapImageRep alloc]
                    initWithBitmapDataPlanes:NULL pixelsWide:n pixelsHigh:n bitsPerSample:8
                    samplesPerPixel:4 hasAlpha:YES isPlanar:NO colorSpaceName:NSDeviceRGBColorSpace
                    bytesPerRow:0 bitsPerPixel:0];
                [NSGraphicsContext saveGraphicsState];
                NSGraphicsContext.currentContext = [NSGraphicsContext graphicsContextWithBitmapImageRep:bitmap];
                [logo drawInRect:NSMakeRect(0,0,n,n)];
                [NSGraphicsContext restoreGraphicsState];
                NSData *png = [bitmap representationUsingType:NSBitmapImageFileTypePNG properties:@{}];
                NSString *file = [NSString stringWithFormat:@"%@/icon_%@x%@%@.png",
                                  @(argv[2]), size, size, scale == 2 ? @"@2x" : @""];
                if (![png writeToFile:file atomically:YES]) return 3;
            }
        }
    }
    return 0;
}
