#import <AppKit/AppKit.h>
#import <Foundation/Foundation.h>
#include <assert.h>
#include <stdio.h>

extern void bw_watchers_start(void (*callback)(double, double));
static int calls = 0;
static double duration = -2;
static void received(double occurredAt, double sleepSeconds) {
    assert(occurredAt > 0);
    calls++;
    duration = sleepSeconds;
}
int main(void) {
    @autoreleasepool {
        bw_watchers_start(received);
        bw_watchers_start(received); // Registration must be idempotent.
        NSNotificationCenter *center = NSWorkspace.sharedWorkspace.notificationCenter;
        [center postNotificationName:NSWorkspaceScreensDidWakeNotification object:nil];
        assert(calls == 0);
        [center postNotificationName:NSWorkspaceDidWakeNotification object:nil];
        assert(calls == 1 && duration == -1); // Sleep started before observation.
        [center postNotificationName:NSWorkspaceDidWakeNotification object:nil];
        assert(calls == 1); // Duplicate wake is ignored.
        [center postNotificationName:NSWorkspaceWillSleepNotification object:nil];
        [center postNotificationName:NSWorkspaceDidWakeNotification object:nil];
        assert(calls == 2 && duration >= 0); // Even a very short sleep is accepted.
        [center postNotificationName:NSWorkspaceDidWakeNotification object:nil];
        assert(calls == 2);
        puts("Native wake observation passed (synthetic notifications; Mac was not put to sleep).");
    }
    return 0;
}
