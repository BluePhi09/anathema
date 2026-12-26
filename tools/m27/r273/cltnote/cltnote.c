// Says that Apple's Command Line Tools don't exist for this Mac, in place of the window that offers to install them.
//
// `xcode-select --install`, and `git`, `clang`, `make`, `python3` ... in /usr/bin without developer tools, send a message
// to com.apple.dt.CommandLineTools.installondemand. Apple's window behind that name leads through a licence to a package
// for macOS 27 that is marked for arm64 only, and Installer refuses such packages on Intel. The installer switches Apple's
// agent off (PLIST.off) and puts this one in its place, for every account.
//
// The message isn't read. This program downloads nothing, opens no files and starts nothing.
//
// No SDK needed: the few declarations are written out here, and the .tbd files list the symbols (build.sh).
typedef const void *CFTypeRef;
typedef signed char Boolean;
typedef struct { long version; void *info, *retain, *release, *describe; } CFMessagePortContext;
typedef CFTypeRef (*Callback)(CFTypeRef port, int id, CFTypeRef data, void *info);
extern const CFTypeRef kCFRunLoopDefaultMode;
#define S(s) ((CFTypeRef)__builtin___CFStringMakeConstantString(s))
CFTypeRef CFMessagePortCreateLocal(CFTypeRef alloc, CFTypeRef name, Callback cb, CFMessagePortContext *c, Boolean *free_info);
CFTypeRef CFMessagePortCreateRunLoopSource(CFTypeRef alloc, CFTypeRef port, long order);
CFTypeRef CFRunLoopGetCurrent(void);
void CFRunLoopAddSource(CFTypeRef loop, CFTypeRef source, CFTypeRef mode);
void CFRunLoopRun(void);
int CFUserNotificationDisplayAlert(double timeout, unsigned long flags, CFTypeRef icon, CFTypeRef sound, CFTypeRef strings,
	CFTypeRef header, CFTypeRef message, CFTypeRef button, CFTypeRef button2, CFTypeRef button3, unsigned long *answer);
struct dispatch_queue_s *dispatch_get_global_queue(long priority, unsigned long flags);
void dispatch_async_f(struct dispatch_queue_s *q, void *info, void (*f)(void *));
void exit(int) __attribute__((noreturn));

static void show(void *unused) {
	unsigned long answer;
	// Not ...DisplayNotice: that returns at once, this program ends, and each further `git` puts one more notice on the pile.
	CFUserNotificationDisplayAlert(0, 1 /* note */, 0, 0, 0, S("The Command Line Tools aren’t available for this Mac"),
		S("Apple offers its Command Line Tools for macOS 27 for Apple silicon only."), 0 /* OK */, 0, 0, &answer);
	exit(0); // launchd starts it again for the next message
}

// The caller waits for the reply, so the notice is shown beside this loop. One notice, however many ask meanwhile.
static CFTypeRef asked(CFTypeRef port, int id, CFTypeRef data, void *info) {
	static int shown;
	if (!shown++) dispatch_async_f(dispatch_get_global_queue(0, 0), 0, show);
	return 0;
}

int main(void) {
	CFTypeRef port = CFMessagePortCreateLocal(0, S("com.apple.dt.CommandLineTools.installondemand"), asked, 0, 0);
	if (!port) return 1; // somebody else has the name
	CFRunLoopAddSource(CFRunLoopGetCurrent(), CFMessagePortCreateRunLoopSource(0, port, 0), kCFRunLoopDefaultMode);
	CFRunLoopRun();
	return 1;
}
