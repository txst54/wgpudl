
    precision mediump float;

    varying vec4 lightDir;
    varying vec4 normal;    
	
    
    void main () {
        vec3 kd;
        if (normal.x == 1.0 || normal.x == -1.0) {
            kd = vec3(1.0, 0.0, 0.0);
        } else if (normal.y == 1.0 || normal.y == -1.0) {
            kd = vec3(0.0, 1.0, 0.0);
        } else {
            kd = vec3(0.0, 0.0, 1.0);
        }
        gl_FragColor = vec4(clamp(kd * abs(dot(normalize(lightDir), normalize(normal))), 0., 1.), 1.0);
    }
