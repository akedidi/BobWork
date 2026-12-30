#import <UIKit/UIKit.h>
#import <Python/Python.h>
#import "BobPythonHost.h"

@interface SmokeDelegate : UIResponder <UIApplicationDelegate, UIWindowSceneDelegate>
@property(strong, nonatomic) UIWindow *window;
@property(strong, nonatomic) UITextView *text;
@property(strong, nonatomic) NSMutableArray *events;
@property(strong, nonatomic) NSString *documents;
@property(nonatomic) BOOL agentPassed;
@end

@implementation SmokeDelegate
- (void)record:(NSDictionary *)event {
  [self.events addObject:event];
  self.text.text = [self.events.description stringByAppendingString:@"\n\nReal embedded Agno · test model on device · no Desktop"];
  NSData *data = [NSJSONSerialization dataWithJSONObject:self.events options:NSJSONWritingPrettyPrinted error:nil];
  [data writeToFile:[self.documents stringByAppendingPathComponent:@"events.json"] atomically:YES];
  NSLog(@"BobAgnoSmoke %@", event);
}
- (void)result:(NSDictionary *)result {
  [self record:result];
  NSData *data = [NSJSONSerialization dataWithJSONObject:result options:NSJSONWritingPrettyPrinted error:nil];
  [data writeToFile:[self.documents stringByAppendingPathComponent:@"result.json"] atomically:YES];
}
- (void)handleEvent:(NSDictionary *)event {
  [self record:event];
  if ([event[@"op"] isEqual:@"tool_request"]) {
    NSDictionary *arguments = event[@"arguments"];
    NSString *relative = arguments[@"path"];
    NSString *root = [self.documents stringByAppendingPathComponent:@"workspace"];
    [[NSFileManager defaultManager] createDirectoryAtPath:root withIntermediateDirectories:YES attributes:nil error:nil];
    NSString *path = [[root stringByAppendingPathComponent:relative ?: @""] stringByStandardizingPath];
    NSString *result;
    NSError *error;
    if (![path hasPrefix:[root stringByAppendingString:@"/"]] || [relative hasPrefix:@"/"]) {
      result = @"ERROR: outside native test workspace";
    } else if ([event[@"name"] isEqual:@"write_file"]) {
      BOOL written = [arguments[@"content"] writeToFile:path atomically:YES encoding:NSUTF8StringEncoding error:&error];
      result = written ? @"{\"written\":true}" : error.localizedDescription;
    } else if ([event[@"name"] isEqual:@"read_file"]) {
      result = [NSString stringWithContentsOfFile:path encoding:NSUTF8StringEncoding error:&error] ?: error.localizedDescription;
    } else result = @"ERROR: unsupported native test tool";
    NSDictionary *reply = @{ @"op": @"tool_result", @"sessionId": event[@"sessionId"], @"id": event[@"id"], @"result": result ?: @"ERROR" };
    NSData *data = [NSJSONSerialization dataWithJSONObject:reply options:0 error:nil];
    if (!BobPythonDispatch([[NSString alloc] initWithData:data encoding:NSUTF8StringEncoding], &error)) [self result:@{@"success":@NO, @"error":error.localizedDescription}];
  } else if ([event[@"op"] isEqual:@"done"]) {
    NSString *content = [NSString stringWithContentsOfFile:[self.documents stringByAppendingPathComponent:@"workspace/agno-mobile-proof.txt"] encoding:NSUTF8StringEncoding error:nil];
    BOOL success = [event[@"success"] boolValue] && [event[@"output"] containsString:@"AGNO_NATIVE_MOBILE_OK"] && [content isEqual:@"AGNO_NATIVE_MOBILE_OK"];
    NSArray *calls = [self.events filteredArrayUsingPredicate:[NSPredicate predicateWithFormat:@"op == %@", @"tool_request"]];
    if ([event[@"sessionId"] isEqual:@"native-smoke"]) {
      self.agentPassed = success && calls.count == 2;
      if (!self.agentPassed) { [self result:@{@"success":@NO, @"error":@"Single-agent validation failed"}]; return; }
      PyGILState_STATE gil = PyGILState_Ensure();
      int status = PyRun_SimpleString("import model_fixture; model_fixture.start_team()");
      PyGILState_Release(gil);
      if (status != 0) [self result:@{@"success":@NO, @"error":@"Cannot start team validation"}];
      return;
    }
    BOOL memberRan = [event[@"agents_executed"] containsObject:@"mobile worker"];
    [self result:@{@"success":@(self.agentPassed && success && calls.count == 3 && memberRan), @"engine":@"Agno 3.0.10 / CPython 3.13.18", @"platform":@"iOS arm64 simulator", @"model":@"deterministic fixture inside this app", @"nativeToolCalls":@(calls.count), @"singleAgent":@(self.agentPassed), @"teamMemberExecuted":@(memberRan), @"fileContent":content ?: @"", @"desktopConnection":@NO}];
  } else if ([event[@"op"] isEqual:@"error"]) [self result:@{@"success":@NO, @"error":event[@"message"] ?: @"Unknown error"}];
}
- (BOOL)application:(UIApplication *)application didFinishLaunchingWithOptions:(NSDictionary *)options {
  return YES;
}
- (void)scene:(UIScene *)scene willConnectToSession:(UISceneSession *)session options:(UISceneConnectionOptions *)options {
  self.documents = NSSearchPathForDirectoriesInDomains(NSDocumentDirectory, NSUserDomainMask, YES).firstObject;
  self.events = [NSMutableArray new];
  self.window = [[UIWindow alloc] initWithWindowScene:(UIWindowScene *)scene];
  UIViewController *controller = [UIViewController new];
  self.text = [[UITextView alloc] initWithFrame:self.window.bounds];
  self.text.backgroundColor = [UIColor colorWithRed:0.04 green:0.06 blue:0.1 alpha:1];
  self.text.textColor = UIColor.whiteColor;
  self.text.font = [UIFont monospacedSystemFontOfSize:13 weight:UIFontWeightRegular];
  self.text.editable = NO;
  self.text.text = @"Starting CPython and real Agno inside this iOS app…";
  controller.view = self.text;
  self.window.rootViewController = controller;
  [self.window makeKeyAndVisible];
  dispatch_async(dispatch_get_global_queue(QOS_CLASS_USER_INITIATED, 0), ^{
    NSError *error;
    if (!BobPythonStart(NSBundle.mainBundle.bundlePath, ^(NSDictionary *event) { [self handleEvent:event]; }, &error)) {
      dispatch_async(dispatch_get_main_queue(), ^{ [self result:@{@"success":@NO, @"error":error.localizedDescription}]; });
      return;
    }
    PyGILState_STATE gil = PyGILState_Ensure();
    int status = PyRun_SimpleString("import model_fixture; model_fixture.start()");
    PyGILState_Release(gil);
    if (status != 0) dispatch_async(dispatch_get_main_queue(), ^{ [self result:@{@"success":@NO, @"error":@"Cannot start in-app model fixture; see native log"}]; });
  });
}
@end

int main(int argc, char *argv[]) {
  @autoreleasepool { return UIApplicationMain(argc, argv, nil, NSStringFromClass(SmokeDelegate.class)); }
}
