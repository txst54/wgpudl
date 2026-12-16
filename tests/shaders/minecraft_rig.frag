
    precision mediump float;

    varying vec4 lightDir;
    varying vec2 uv;
    varying vec4 normal;

    void main () {
        // vec3 kd = vec3(1.0/255.0,175.0/255.0,174.0/255.0);
        // vec3 ka = vec3(0.1, 0.1, 0.1);
        //
        // float dot_nl = dot(normalize(lightDir), normalize(normal));
	    // dot_nl = clamp(dot_nl, 0.3, 1.0);
        //
        // gl_FragColor = vec4(clamp(ka + dot_nl * kd, 0.0, 1.0), 1.0);
        gl_FragColor = vec4((normal.x + 1.0)/2.0, (normal.y + 1.0)/2.0, (normal.z + 1.0)/2.0,1.0);
    }
