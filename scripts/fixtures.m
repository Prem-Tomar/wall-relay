// Generate original 8K test patterns locally instead of storing large images in Git.
#import <Foundation/Foundation.h>
#import <ImageIO/ImageIO.h>
#import <CoreGraphics/CoreGraphics.h>

static const unsigned colors[][6] = {
    {0x234788, 0xffcca9, 0xffece1, 0x9586b7, 0x464f90, 0x161a45},
    {0xf77152, 0xffda93, 0xfff5b4, 0xf48863, 0xa43b56, 0x360f37},
    {0x247687, 0xa5dfcf, 0xffefcd, 0x69ac9f, 0x236361, 0x052f39},
    {0x423279, 0xe697c3, 0xffbfad, 0x955996, 0x473079, 0x190d41},
    {0x77b7ce, 0xfff9da, 0xffffff, 0x6eb5c4, 0x3168ab, 0x112658},
    {0x111541, 0x247cac, 0xbcefff, 0x3d638e, 0x21365a, 0x0c1433},
};

static CGColorRef rgb(unsigned hex) {
    return CGColorCreateGenericRGB(((hex>>16)&255)/255.,((hex>>8)&255)/255.,(hex&255)/255.,1);
}

static void gradient(CGContextRef ctx, unsigned a, unsigned b, double y1, double y2) {
    NSArray *pair = @[CFBridgingRelease(rgb(a)), CFBridgingRelease(rgb(b))];
    CGGradientRef g=CGGradientCreateWithColors(NULL,(__bridge CFArrayRef)pair,NULL);
    CGContextDrawLinearGradient(ctx,g,CGPointMake(0,y1),CGPointMake(0,y2),
        kCGGradientDrawsBeforeStartLocation|kCGGradientDrawsAfterEndLocation);
    CGGradientRelease(g);
}

static void fixture(NSString *folder, int variant, BOOL portrait) {
    NSArray *names = @[@"Alpenglow", @"Ember", @"Evergreen", @"Iris", @"Solstice", @"Twilight"];
    NSString *file = [NSString stringWithFormat:@"%@/%@-%@.jpg",folder,names[variant],portrait ? @"tall" : @"wide"];
    size_t w = portrait ? 4320 : 7680, h = portrait ? 7680 : 4320;
    CGColorSpaceRef space = CGColorSpaceCreateWithName(kCGColorSpaceSRGB);
    CGContextRef c = CGBitmapContextCreate(NULL,w,h,8,w*4,space,(CGBitmapInfo)kCGImageAlphaNoneSkipLast);
    CGColorSpaceRelease(space);
    if (!c) exit(1);
    const unsigned *p = colors[variant];
    gradient(c,p[0],p[1],h,h*.45);
    CGColorRef sun = rgb(p[2]);
    CGContextSetFillColorWithColor(c,sun);
    double r = (variant==5 ? .042 : .084)*MIN(w,h);
    CGContextFillEllipseInRect(c, CGRectMake(w*(.32+.35*(variant%2))-r,h*.64-r,2*r,2*r));
    CGColorRelease(sun);
    for (int layer=0; layer<5; layer++) {
        CGContextSaveGState(c);
        CGContextMoveToPoint(c,0,0);
        double base=.52-.078*layer;
        for (int x=0;x<=(int)w;x+=2) {
            double t=(double)x/w+variant*2.13+layer*.31;
            double y=base+.09*sin(t*6.7)+.047*cos(t*10.38);
            if (variant%2==0) {
                for (double f=21;f<2000;f*=2.13) y+=sin(t*f)/f;
            }
            CGContextAddLineToPoint(c,x,h*y);
        }
        CGContextAddLineToPoint(c,w,0);
        CGContextClip(c);
        gradient(c,p[3+layer/2],p[layer<3 ? 4 : 5],h*(base+.11),h*(base-.17));
        CGContextRestoreGState(c);
    }
    CGImageRef image = CGBitmapContextCreateImage(c);
    CGImageDestinationRef dest=CGImageDestinationCreateWithURL(
        (__bridge CFURLRef)[NSURL fileURLWithPath:file], CFSTR("public.jpeg"),1,NULL);
    if (!dest) exit(2);
    CGImageDestinationAddImage(dest,image,(__bridge CFDictionaryRef)@{
        (__bridge NSString *)kCGImageDestinationLossyCompressionQuality:@0.93});
    if (!CGImageDestinationFinalize(dest)) exit(3);
    CFRelease(dest);
    CGImageRelease(image);
    CGContextRelease(c);
}

int main(void) {
    NSString *folder = @"target/Horizons";
    @autoreleasepool {
        if (![NSFileManager.defaultManager createDirectoryAtPath:folder
                 withIntermediateDirectories:YES attributes:nil error:nil]) return 1;
    }
    for(int i=0;i<6;i++) for(int j=0;j<2;j++) @autoreleasepool {
        fixture(folder,i,j);
    }
    return 0;
}
