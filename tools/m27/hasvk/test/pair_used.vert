#version 450
layout(push_constant)uniform P{vec4 a;}p;void main(){gl_Position=vec4((gl_VertexIndex&1)*2-1,(gl_VertexIndex>>1&1)*2-1,p.a.x*.1,1);}