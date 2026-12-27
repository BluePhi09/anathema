// OpenCL's CPU engine for Mac Catalyst programs, under the name that opencl273 (../pipeline/gen_cache.py) made up.
//
// opencl273 renames the engine in OpenCL's text, so that OpenCL finds none and Core Image draws in software (with
// OpenGL at first, since fix273ci with its own renderer, which wasn't tried in a Catalyst program without this library).
// Core Image gives a Catalyst program no OpenGL, so without Metal it had no renderer left there: every
// +[CIContext contextWithOptions:] was nil, and Maps ended within a minute (MapKit puts the missing picture of a guide
// into an NSCache). dyld looks for a Catalyst program's libraries in /System/iOSSupport first, and for nobody else's.
// So this library, installed there, gives the engine back to those programs alone; all of it is the re-exported engine.
