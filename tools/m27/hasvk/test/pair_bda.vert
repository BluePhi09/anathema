#version 450
#extension GL_EXT_buffer_reference : require
#extension GL_EXT_shader_explicit_arithmetic_types_int64 : require
layout(buffer_reference, std430, buffer_reference_align = 16) readonly buffer B { vec4 a; };
layout(push_constant) uniform P { uint64_t v; uint64_t f; } p;
void main() { vec4 a = B(p.v).a; gl_Position = vec4(a.x + (gl_VertexIndex & 1) * a.z, a.y + (gl_VertexIndex >> 1 & 1) * a.z, 0, 1); }
