#version 450
layout(input_attachment_index = 2, set = 0, binding = 0) uniform subpassInput s;
layout(location = 0) out vec4 a;
layout(location = 1) out vec4 b;
void main() { a = subpassLoad(s) + vec4(0.25); b = vec4(1, 0.5, 0.25, 1); }
