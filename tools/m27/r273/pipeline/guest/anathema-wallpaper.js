// Settings > Wallpaper has no name and no preview ("?") for the picture a new account's wallpaper store names, until
// Apple's own call has chosen it once. So at login: while the account's store still says exactly what the installer put
// there, choose the same picture through that call, under the name it should be shown with. A store that says anything
// else holds the person's choice: it is left alone. Either way the account is marked and not looked at again.
// Run by net.summyt.anathema.wallpaper with osascript -l JavaScript.
ObjC.import('AppKit');

var PICTURE = '/System/Library/Wallpapers/.default/DefaultAerial.jpg';
var PROVIDER = 'com.apple.wallpaper.extension.image';
var CHOSEN_AT = 1796594400; // the LastSet of the installer's template (payload.rs): any choice writes a newer one

function plain(o) {
    if (o.isKindOfClass($.NSDictionary)) {
        var d = {};
        ObjC.unwrap(o.allKeys).forEach(function (k) { d[k.js] = plain(o.objectForKey(k)); });
        return d;
    }
    if (o.isKindOfClass($.NSArray)) {
        var a = [];
        for (var i = 0; i < o.count; i++) a.push(plain(o.objectAtIndex(i)));
        return a;
    }
    if (o.isKindOfClass($.NSDate)) return o.timeIntervalSince1970;
    if (o.isKindOfClass($.NSString) || o.isKindOfClass($.NSNumber)) return ObjC.unwrap(o);
    return null;
}

// every "Desktop" entry, wherever the store has one (all spaces, the default, single displays and spaces)
function desktops(o, found) {
    if (o === null || typeof o !== 'object') return found;
    Object.keys(o).forEach(function (k) {
        if (k === 'Desktop') found.push(o[k]); else desktops(o[k], found);
    });
    return found;
}

function installers(d) {
    var c = d && d.Content && d.Content.Choices;
    return !!c && c.length === 1 && c[0].Provider === PROVIDER && !!c[0].Files && c[0].Files.length === 1 &&
        c[0].Files[0].relative === 'file://' + PICTURE && d.LastSet === CHOSEN_AT;
}

function untouched(store) {
    var s = $.NSDictionary.dictionaryWithContentsOfFile(store);
    if (s.isNil()) return null;
    var all = desktops(plain(s), []);
    return all.length > 0 && all.every(installers);
}

function run() {
    var home = $.NSHomeDirectory().js, dir = home + '/Library/Application Support/Anathema';
    var mark = dir + '/wallpaper-checked', picture = dir + '/Golden Gate.jpg';
    var store = home + '/Library/Application Support/com.apple.wallpaper/Store/Index.plist';
    var fm = $.NSFileManager.defaultManager;
    function done(what) {
        fm.createDirectoryAtPathWithIntermediateDirectoriesAttributesError(dir, true, $(), null);
        $(what + '\n').writeToFileAtomicallyEncodingError(mark, true, $.NSUTF8StringEncoding, null);
        return what;
    }
    if (fm.fileExistsAtPath(mark)) return 'checked before';
    var was = untouched(store);
    if (was === null) return 'no store yet';
    if (!was) return done('kept: the store holds a choice of its own');

    fm.createDirectoryAtPathWithIntermediateDirectoriesAttributesError(dir, true, $(), null);
    if (!fm.fileExistsAtPath(picture) && !fm.copyItemAtPathToPathError(PICTURE, picture, null))
        return 'could not copy the picture';
    var url = $.NSURL.fileURLWithPath(picture), ws = $.NSWorkspace.sharedWorkspace;
    // the wallpaper agent may still be starting: try for a minute, and believe only the store
    for (var t = 0; t < 12; t++) {
        delay(5);
        var screens = $.NSScreen.screens;
        for (var i = 0; i < screens.count; i++)
            ws.setDesktopImageURLForScreenOptionsError(url, screens.objectAtIndex(i), $({}), null);
        delay(2);
        if (screens.count > 0 && untouched(store) === false) return done('set');
    }
    return 'not set: tried again at the next login';
}
