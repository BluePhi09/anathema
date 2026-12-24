#version 450
layout(push_constant)uniform P{vec4 a;}p;void main(){gl_Position=vec4(p.a.x+(gl_VertexIndex&1)*p.a.z,p.a.y+(gl_VertexIndex>>1&1)*p.a.z,0,1);}