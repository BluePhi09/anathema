// Which files count as macOS's own for Security.framework.
//
// Security does not check the contents of a bundle that lies on the root file system: on a Mac that is the sealed
// system volume, and /Applications, /Users, /Library and the rest are on another one. Anathema has one volume, so
// with Apple's answer every app would be taken as unchanged. Security asks statfs() for MNT_ROOTFS; its import of
// statfs (only Security's, sysfolders.py) comes here instead, and the flag stays on only for a file in the folders that a
// Mac has on its system volume. Everything else gets the answer it has on a Mac: not the root file system.
//
// It only ever takes the flag away. The path is the kernel's own for the file that was reached, so symlinks, "..",
// other spellings of the case and /System/Volumes/Data are gone; if it can't be had, the flag is off.
//
// The bytes go into the cache as they are: no data section, no import but the two calls below.
#include <stdint.h>

struct statfs64 { // <sys/mount.h>, with 64 bit inodes
	uint32_t f_bsize;
	int32_t f_iosize;
	uint64_t f_blocks, f_bfree, f_bavail, f_files, f_ffree, f_fsid;
	uint32_t f_owner, f_type, f_flags;
};
struct attrlist { // <sys/attr.h>
	uint16_t bitmapcount, reserved;
	uint32_t commonattr, volattr, dirattr, fileattr, forkattr;
};
struct answer {
	uint32_t length;
	int32_t offset; // from this field on
	uint32_t size;  // with the NUL
	char path[1024];
};

#define MNT_ROOTFS 0x4000u
#define ATTR_BIT_MAP_COUNT 5
#define ATTR_CMN_FULLPATH 0x08000000u

extern int real_statfs(const char *, struct statfs64 *);
extern int getattrlist(const char *, void *, void *, unsigned long, uint32_t);

static int below(const char *path, const char *list, char fold);

// The folders of the system volume, then what is not on it: the targets of a genuine 27.3's /usr/share/firmlinks that
// lie inside those folders (test_sysfolders.py compares), and the mount points of the other volumes.
#define IN_CODE __attribute__((section("__TEXT,__text"), aligned(1)))
extern const char system_folders[], other_volumes[];

__attribute__((used)) int anathema_statfs(const char *path, struct statfs64 *fs)
{
	int r = real_statfs(path, fs);
	if (r || !(fs->f_flags & MNT_ROOTFS))
		return r;
	fs->f_flags &= ~MNT_ROOTFS;

	struct attrlist want;
	struct answer real;
	want.bitmapcount = ATTR_BIT_MAP_COUNT;
	want.reserved = 0;
	want.commonattr = ATTR_CMN_FULLPATH;
	want.volattr = want.dirattr = want.fileattr = want.forkattr = 0;
	if (getattrlist(path, &want, &real, sizeof real, 0)) // 0: follows symlinks, as statfs does
		return 0;
	// a length above the buffer's is a path that was cut off
	if (real.length > sizeof real || real.offset != 8 || real.size < 2 || real.size > sizeof real.path || real.size > real.length - 12 ||
	    real.path[real.size - 1])
		return 0;
	if (below(real.path, system_folders, 0) && !below(real.path, other_volumes, 0x20))
		fs->f_flags |= MNT_ROOTFS;
	return 0;
}

// Whether path is one of the folders in list or lies in it. fold 0x20 takes capitals and small letters as the same, for
// the folders that are refused: the volume does too, and a name could have been kept as somebody typed it.
static __attribute__((noinline)) int below(const char *path, const char *list, char fold)
{
	for (; *list; list++) {
		const char *p = path;
		while (*list && !((*p ^ *list) & ~fold))
			p++, list++;
		if (!*list && (!*p || *p == '/'))
			return 1;
		while (*list)
			list++;
	}
	return 0;
}

IN_CODE const char system_folders[] = "/System\0/usr\0/bin\0/sbin\0";
IN_CODE const char other_volumes[] =
	"/System/Volumes\0"
	"/System/Library/Caches\0"
	"/System/Library/Assets\0"
	"/System/Library/PreinstalledAssets\0"
	"/System/Library/AssetsV2\0"
	"/System/Library/PreinstalledAssetsV2\0"
	"/System/Library/CoreServices/CoreTypes.bundle/Contents/Library\0"
	"/System/Library/Speech\0"
	"/usr/local\0"
	"/usr/libexec/cups\0"
	"/usr/share/snmp\0";
