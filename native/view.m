#import <AppKit/AppKit.h>
#import <WebKit/WebKit.h>

// The document lives on a session-specific loopback origin. No native script bridge.
@interface ArtworkView : WKWebView<WKNavigationDelegate>
@property(nonatomic,copy) NSString *entry;
@end
@implementation ArtworkView
- (void)webView:(WKWebView *)webView decidePolicyForNavigationAction:(WKNavigationAction *)action decisionHandler:(void (^)(WKNavigationActionPolicy))handler {
    NSURL *url = action.request.URL;
    BOOL ok = action.targetFrame && [url.absoluteString hasPrefix:self.entry];
    handler(ok ? WKNavigationActionPolicyAllow : WKNavigationActionPolicyCancel);
}
@end
void ipfs_view(void *parent, const char *path) {
    NSView *host=(__bridge NSView *)parent;
    WKWebViewConfiguration *config=[WKWebViewConfiguration new];
    config.websiteDataStore=WKWebsiteDataStore.nonPersistentDataStore;
    config.preferences.javaScriptCanOpenWindowsAutomatically=NO;
    // RTC connections are outside the fetch directives of the document CSP.
    NSString *source=@"for(const k of ['RTCPeerConnection','webkitRTCPeerConnection','WebTransport']){try{Object.defineProperty(window,k,{value:undefined,writable:false,configurable:false})}catch{}}";
    WKUserScript *guard=[[WKUserScript alloc] initWithSource:source injectionTime:WKUserScriptInjectionTimeAtDocumentStart forMainFrameOnly:NO];
    [config.userContentController addUserScript:guard];
    config.mediaTypesRequiringUserActionForPlayback=WKAudiovisualMediaTypeAll;
    ArtworkView *web=[[ArtworkView alloc] initWithFrame:host.bounds configuration:config];
    web.autoresizingMask=NSViewWidthSizable|NSViewHeightSizable;
    NSString *url=[NSString stringWithUTF8String:path];
    web.entry=[url substringToIndex:[url rangeOfString:@"/" options:NSBackwardsSearch].location+1];
    web.navigationDelegate=web;
    [host addSubview:web];
    [web loadRequest:[NSURLRequest requestWithURL:[NSURL URLWithString:url]]];
}
