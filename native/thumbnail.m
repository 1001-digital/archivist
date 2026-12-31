#import <AppKit/AppKit.h>
#import <AVFoundation/AVFoundation.h>
#import <ImageIO/ImageIO.h>
#import <WebKit/WebKit.h>

static NSData *png(CGImageRef image) {
    if (!image) return nil;
    NSBitmapImageRep *bitmap = [[NSBitmapImageRep alloc] initWithCGImage:image];
    return [bitmap representationUsingType:NSBitmapImageFileTypePNG properties:@{}];
}

static NSData *downsample(NSData *data) {
    CGImageSourceRef source = CGImageSourceCreateWithData((__bridge CFDataRef)data, NULL);
    if (!source) return nil;
    NSDictionary *properties = CFBridgingRelease(CGImageSourceCopyPropertiesAtIndex(source, 0, NULL));
    double width = [properties[(__bridge NSString *)kCGImagePropertyPixelWidth] doubleValue];
    double height = [properties[(__bridge NSString *)kCGImagePropertyPixelHeight] doubleValue];
    CGImageRef image = NULL;
    if (width > 0 && height > 0 && width * height <= 64000000) {
        NSDictionary *options = @{
            (__bridge NSString *)kCGImageSourceCreateThumbnailFromImageAlways: @YES,
            (__bridge NSString *)kCGImageSourceThumbnailMaxPixelSize: @400,
            (__bridge NSString *)kCGImageSourceCreateThumbnailWithTransform: @YES
        };
        image = CGImageSourceCreateThumbnailAtIndex(source, 0, (__bridge CFDictionaryRef)options);
    }
    CFRelease(source);
    NSData *result = png(image);
    if (image) CGImageRelease(image);
    return result;
}

static NSData *poster(NSData *data) {
    NSURL *file = [[NSURL fileURLWithPath:NSTemporaryDirectory() isDirectory:YES]
        URLByAppendingPathComponent:[NSUUID.UUID.UUIDString stringByAppendingPathExtension:@"mp4"]];
    if (![data writeToURL:file options:NSDataWritingWithoutOverwriting error:NULL]) return nil;
    @try {
        AVURLAsset *asset = [AVURLAsset URLAssetWithURL:file options:@{
            AVURLAssetReferenceRestrictionsKey: @(AVAssetReferenceRestrictionForbidAll)
        }];
        AVAssetImageGenerator *generator = [AVAssetImageGenerator assetImageGeneratorWithAsset:asset];
        generator.maximumSize = CGSizeMake(400, 400);
        generator.appliesPreferredTrackTransform = YES;
        dispatch_semaphore_t done = dispatch_semaphore_create(0);
        __block NSData *result = nil;
        [generator generateCGImagesAsynchronouslyForTimes:@[[NSValue valueWithCMTime:CMTimeMake(1,2)]]
            completionHandler:^(CMTime requested, CGImageRef image, CMTime actual,
                                AVAssetImageGeneratorResult status, NSError *error) {
                (void)requested;
                (void)actual;
                if (!error && status == AVAssetImageGeneratorSucceeded) result = png(image);
                dispatch_semaphore_signal(done);
            }];
        if (dispatch_semaphore_wait(done, dispatch_time(DISPATCH_TIME_NOW, 10 * NSEC_PER_SEC))) {
            [generator cancelAllCGImageGeneration];
            return nil;
        }
        return result;
    } @finally {
        [NSFileManager.defaultManager removeItemAtURL:file error:NULL];
    }
}

// Use WebKit's image context for SVG text and foreignObject. The only markup
// in the page is our own template. The artwork cannot navigate or run scripts.
@interface SVGSnapshot : NSObject<WKNavigationDelegate>
@property(nonatomic,strong) WKWebView *view;
@property(nonatomic,copy) void (^finish)(NSData *);
@end
@implementation SVGSnapshot
- (void)start:(NSData *)data {
    WKWebViewConfiguration *config = [WKWebViewConfiguration new];
    config.websiteDataStore = WKWebsiteDataStore.nonPersistentDataStore;
    config.defaultWebpagePreferences.allowsContentJavaScript = NO;
    self.view = [[WKWebView alloc] initWithFrame:NSMakeRect(0,0,400,400) configuration:config];
    self.view.navigationDelegate = self;
    NSString *html = [NSString stringWithFormat:
        @"<meta http-equiv=\"Content-Security-Policy\" content=\"default-src 'none'; img-src data:; style-src 'unsafe-inline'\">"
         "<body style='margin:0'><img style='width:400px;height:400px;object-fit:contain' src='data:image/svg+xml;base64,%@'>",
        [data base64EncodedStringWithOptions:0]];
    [self.view loadHTMLString:html baseURL:nil];
}
- (void)webView:(WKWebView *)web didFinishNavigation:(WKNavigation *)navigation {
    [web takeSnapshotWithConfiguration:nil completionHandler:^(NSImage *image, NSError *error) {
        self.finish(error ? nil : png([image CGImageForProposedRect:NULL context:nil hints:nil]));
    }];
}
- (void)webView:(WKWebView *)web didFailNavigation:(WKNavigation *)navigation withError:(NSError *)error {
    self.finish(nil);
}
@end

static NSData *renderSVG(NSData *data) {
    if (NSThread.isMainThread) return nil;
    dispatch_semaphore_t done = dispatch_semaphore_create(0);
    __block NSData *result = nil;
    SVGSnapshot *job = [SVGSnapshot new];
    job.finish = ^(NSData *bytes) {
        result = bytes;
        dispatch_semaphore_signal(done);
    };
    dispatch_async(dispatch_get_main_queue(), ^{ [job start:data]; });
    long timeout = dispatch_semaphore_wait(done, dispatch_time(DISPATCH_TIME_NOW, 8 * NSEC_PER_SEC));
    dispatch_async(dispatch_get_main_queue(), ^{
        [job.view stopLoading];
        job.view = nil;
    });
    return timeout ? nil : result;
}

void archivist_thumbnail(int kind, const void *bytes, size_t length, void *target,
                         void (*writePNG)(void *, const void *, size_t)) {
    @autoreleasepool {
        NSData *input = [NSData dataWithBytesNoCopy:(void *)bytes length:length freeWhenDone:NO];
        NSData *output = kind == 1 ? downsample(input) : kind == 2 ? poster(input) : renderSVG([NSData dataWithBytes:bytes length:length]);
        if (output.length) writePNG(target, output.bytes, output.length);
    }
}
