#import <AVFoundation/AVFoundation.h>
#import <CoreMedia/CoreMedia.h>
#import <CoreVideo/CoreVideo.h>

// Use only the file's first video track. Each reader belongs to one worker.
static AVAssetTrack *videoTrack(AVAsset *asset, CGRect *bounds) {
    AVAssetTrack *track = [asset tracksWithMediaType:AVMediaTypeVideo].firstObject;
    if (!track) return nil;
    *bounds = CGRectApplyAffineTransform((CGRect){CGPointZero, track.naturalSize},
                                        track.preferredTransform);
    CGFloat w = bounds->size.width, h = bounds->size.height;
    return w >= 1 && h >= 1 && w <= 16384 && h <= 16384 && w*h <= 70000000 ? track : nil;
}

bool wr_video_size(const char *file, uint32_t *w, uint32_t *h) {
    @autoreleasepool {
        AVAsset *asset = [AVURLAsset URLAssetWithURL:[NSURL fileURLWithPath:@(file)] options:nil];
        CGRect bounds;
        if (!videoTrack(asset, &bounds)) return false;
        *w = (uint32_t)round(bounds.size.width);
        *h = (uint32_t)round(bounds.size.height);
        return true;
    }
}

void *wr_video_open(const char *file, uint32_t w, uint32_t h) {
    @autoreleasepool {
        AVAsset *asset = [AVURLAsset URLAssetWithURL:[NSURL fileURLWithPath:@(file)] options:nil];
        CGRect bounds;
        AVAssetTrack *track = videoTrack(asset, &bounds);
        if (!track || !CMTIME_IS_NUMERIC(asset.duration)) return NULL;
        AVAssetReader *reader = [[AVAssetReader alloc] initWithAsset:asset error:nil];
        if (!reader) return NULL;
        AVAssetReaderVideoCompositionOutput *out =
            [[AVAssetReaderVideoCompositionOutput alloc] initWithVideoTracks:@[track]
                videoSettings:@{(__bridge NSString *)kCVPixelBufferPixelFormatTypeKey:
                                @(kCVPixelFormatType_32BGRA)}];
        AVMutableVideoComposition *composition = [AVMutableVideoComposition videoComposition];
        composition.renderSize = CGSizeMake(w,h);
        composition.frameDuration = CMTimeMake(1,30);
        composition.sourceTrackIDForFrameTiming = track.trackID;
        AVMutableVideoCompositionInstruction *instruction = [AVMutableVideoCompositionInstruction videoCompositionInstruction];
        instruction.timeRange = CMTimeRangeMake(kCMTimeZero,asset.duration);
        AVMutableVideoCompositionLayerInstruction *layer =
            [AVMutableVideoCompositionLayerInstruction videoCompositionLayerInstructionWithAssetTrack:track];
        CGAffineTransform t = track.preferredTransform;
        t.tx -= bounds.origin.x;
        t.ty -= bounds.origin.y;
        t = CGAffineTransformConcat(t, CGAffineTransformMakeScale(w/bounds.size.width,h/bounds.size.height));
        [layer setTransform:t atTime:kCMTimeZero];
        instruction.layerInstructions = @[layer];
        composition.instructions = @[instruction];
        out.videoComposition = composition;
        out.alwaysCopiesSampleData = NO;
        if (![reader canAddOutput:out]) return NULL;
        [reader addOutput:out];
        if (![reader startReading]) return NULL;
        return (__bridge_retained void *)reader;
    }
}

// Caller supplies exactly w*h RGBA pixels. 0 is end of stream, -1 is failure.
int wr_video_read(void *handle, uint8_t *rgba, uint32_t w, uint32_t h, double *at, double *duration) {
    @autoreleasepool {
        AVAssetReader *reader = (__bridge AVAssetReader *)handle;
        CMSampleBufferRef sample = [reader.outputs.firstObject copyNextSampleBuffer];
        if (!sample) return reader.status == AVAssetReaderStatusCompleted ? 0 : -1;
        *at = CMTimeGetSeconds(CMSampleBufferGetPresentationTimeStamp(sample));
        *duration = CMTimeGetSeconds(CMSampleBufferGetDuration(sample));
        CVPixelBufferRef buffer = CMSampleBufferGetImageBuffer(sample);
        bool valid = buffer && isfinite(*at) && CVPixelBufferGetWidth(buffer) == w &&
            CVPixelBufferGetHeight(buffer) == h &&
            CVPixelBufferGetPixelFormatType(buffer) == kCVPixelFormatType_32BGRA &&
            CVPixelBufferLockBaseAddress(buffer,kCVPixelBufferLock_ReadOnly) == kCVReturnSuccess;
        if (valid) {
            const uint8_t *data = CVPixelBufferGetBaseAddress(buffer);
            size_t stride = CVPixelBufferGetBytesPerRow(buffer);
            valid = data && stride >= 4*w;
            for (size_t y=0; valid && y<h; ++y) {
                const uint8_t *src = data + y*stride;
                for (size_t x=0; x<w; ++x,src+=4,rgba+=4) {
                    rgba[0]=src[2]; rgba[1]=src[1]; rgba[2]=src[0]; rgba[3]=255;
                }
            }
            CVPixelBufferUnlockBaseAddress(buffer,kCVPixelBufferLock_ReadOnly);
        }
        CFRelease(sample);
        return valid ? 1 : -1;
    }
}

void wr_video_drop(void *handle) {
    @autoreleasepool {
        AVAssetReader *reader = (__bridge_transfer AVAssetReader *)handle;
        if (reader.status == AVAssetReaderStatusReading) [reader cancelReading];
    }
}
