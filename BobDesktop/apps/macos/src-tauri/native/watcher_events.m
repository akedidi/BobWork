#import <AppKit/AppKit.h>
#import <Foundation/Foundation.h>

// NSWorkspace notifications cover actual system sleep/wake; screen dimming or
// unlocking alone must not fabricate a wake. Registration lives on the main runloop.
typedef void (*BWWatcherWakeCallback)(double occurredAt, double sleepSeconds);
static id sleepObserver;
static id wakeObserver;
static NSTimeInterval sleptAt = 0;
static NSTimeInterval lastWake = 0;
void bw_watchers_start(BWWatcherWakeCallback callback) {
    void (^install)(void) = ^{
        if (wakeObserver) return;
        NSNotificationCenter *center = NSWorkspace.sharedWorkspace.notificationCenter;
        sleepObserver = [center addObserverForName:NSWorkspaceWillSleepNotification object:nil queue:NSOperationQueue.mainQueue usingBlock:^(NSNotification *__unused note) {
            sleptAt = NSDate.date.timeIntervalSince1970;
            lastWake = 0; // A new sleep cycle may be arbitrarily short.
        }];
        wakeObserver = [center addObserverForName:NSWorkspaceDidWakeNotification object:nil queue:NSOperationQueue.mainQueue usingBlock:^(NSNotification *__unused note) {
            NSTimeInterval now = NSDate.date.timeIntervalSince1970;
            if (lastWake > 0 && now - lastWake < 2) return;
            lastWake = now;
            double duration = sleptAt > 0 ? MAX(0, now - sleptAt) : -1;
            sleptAt = 0;
            callback(now, duration);
        }];
    };
    if (NSThread.isMainThread) install(); else dispatch_async(dispatch_get_main_queue(), install);
}
