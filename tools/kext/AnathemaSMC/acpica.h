// The few ACPICA calls AppleACPIPlatform exports that this kext uses, with the x86_64 layouts of ACPI_BUFFER and
// ACPI_OBJECT (acpica 20160930, actypes.h). Declared here because ACPICA's headers are not in xnu.
#pragma once
#include <libkern/OSTypes.h>

struct AcpiBuffer {
	UInt64 length;
	void *pointer;
};

enum : UInt32 { kAcpiInteger = 1, kAcpiString = 2, kAcpiBuffer = 3, kAcpiPackage = 4 };

// integer: value. string and buffer: count bytes at string. package: count objects at elements.
struct AcpiObject {
	UInt32 type;
	UInt32 count;
	union {
		UInt64 integer;
		const char *string;
		const AcpiObject *elements;
	};
	UInt64 unused;
};
static_assert(sizeof(AcpiObject) == 24, "ACPI_OBJECT is as large as its processor member");

typedef UInt32 (*AcpiWalkCallback)(void *handle, UInt32 level, void *context, void **result);

extern "C" {
// calls back for each device whose _HID or _CID is hid, except those whose _STA says absent (one whose _STA
// fails is still listed)
UInt32 AcpiGetDevices(char *hid, AcpiWalkCallback callback, void *context, void **result);
UInt32 AcpiEvaluateObject(void *handle, char *path, void *arguments, AcpiBuffer *result);
UInt32 AcpiGetName(void *handle, UInt32 type, AcpiBuffer *name);
}
