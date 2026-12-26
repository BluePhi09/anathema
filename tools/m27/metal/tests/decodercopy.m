// SPDX-License-Identifier: MIT
// decodercopy.m: does the video decoder's service stay fast when a program wants its pictures copied (runtime/gate.m, kPicturesInMemory)?
//   clang -O2 -fobjc-arc -arch x86_64 -mmacosx-version-min=14.0 tests/decodercopy.m -framework Foundation -framework AVFoundation \
//     -framework VideoToolbox -framework CoreMedia -framework CoreVideo -o decodercopy && codesign -s - decodercopy
//   ./decodercopy FILE.mp4 [PICTURES]     (H.264 or HEVC, 1920x1080, 60 pictures or more)
// Decodes the same pictures as the decoder hands them out, then fit for OpenGL (what Firefox asks for) and as BGRA: both make VideoToolbox copy each
// one. Exit 1 when a copied way has less than half the speed: Metal does the copies, up to the card and back. Exit 4: nothing was decoded.
#import <AVFoundation/AVFoundation.h>
#import <VideoToolbox/VideoToolbox.h>
#include <stdatomic.h>

static atomic_int got;
static void picture(void *c, void *f, OSStatus s, VTDecodeInfoFlags i, CVImageBufferRef b, CMTime t, CMTime d) { if (!s && b) atomic_fetch_add(&got, 1); }

static double rate(NSArray *in, CMFormatDescriptionRef of, NSDictionary *want)
{
	VTDecompressionOutputCallbackRecord cb = {picture, NULL};
	VTDecompressionSessionRef s = NULL;
	if (VTDecompressionSessionCreate(NULL, of, NULL, (__bridge CFDictionaryRef)want, &cb, &s)) return 0;
	atomic_store(&got, 0);
	const uint64_t t = clock_gettime_nsec_np(CLOCK_UPTIME_RAW);
	for (id x in in) VTDecompressionSessionDecodeFrame(s, (__bridge CMSampleBufferRef)x, kVTDecodeFrame_EnableAsynchronousDecompression, NULL, NULL);
	VTDecompressionSessionWaitForAsynchronousFrames(s);
	const double secs = (clock_gettime_nsec_np(CLOCK_UPTIME_RAW) - t) / 1e9;
	VTDecompressionSessionInvalidate(s);
	CFRelease(s);
	return got == (int)in.count ? got / secs : 0;
}

int main(int argc, char **argv)
{
	@autoreleasepool {
		if (argc < 2) return 2;
		AVURLAsset *a = [AVURLAsset assetWithURL:[NSURL fileURLWithPath:@(argv[1])]];
		AVAssetTrack *t = [a tracksWithMediaType:AVMediaTypeVideo].firstObject;
		AVAssetReader *r = t ? [AVAssetReader assetReaderWithAsset:a error:nil] : nil;
		if (!r) return printf("VOID: no video in %s\n", argv[1]), 4;
		AVAssetReaderTrackOutput *o = [AVAssetReaderTrackOutput assetReaderTrackOutputWithTrack:t outputSettings:nil];
		[r addOutput:o];
		[r startReading];
		NSMutableArray *in = [NSMutableArray new];
		const NSUInteger most = argc > 2 ? atoi(argv[2]) : 60;
		for (CMSampleBufferRef b; in.count < most && (b = [o copyNextSampleBuffer]); CFRelease(b))
			if (CMSampleBufferGetDataBuffer(b)) [in addObject:(__bridge id)b];
		if (!in.count) return printf("VOID: no samples\n"), 4;
		CMFormatDescriptionRef of = CMSampleBufferGetFormatDescription((__bridge CMSampleBufferRef)in[0]);
		NSString *pf = (id)kCVPixelBufferPixelFormatTypeKey;
		const double own = rate(in, of, nil);
		const double gl = rate(in, of, @{pf: @(kCVPixelFormatType_420YpCbCr8BiPlanarVideoRange), (id)kCVPixelBufferOpenGLCompatibilityKey: @YES});
		const double bgra = rate(in, of, @{pf: @(kCVPixelFormatType_32BGRA)});
		if (!own || !gl || !bgra) return printf("VOID: not every picture came (%.1f %.1f %.1f)\n", own, gl, bgra), 4;
		const int bad = gl < own / 2 || bgra < own / 2;
		printf("%s decoder's own %.1f, for OpenGL %.1f, BGRA %.1f pictures/s\n", bad ? "FAIL" : "PASS", own, gl, bgra);
		return bad;
	}
}
