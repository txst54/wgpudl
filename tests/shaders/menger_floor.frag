
    precision mediump float;

    varying vec4 lightDir;
    varying vec4 normal;    
    varying vec3 vertPos;
	
    
    void main () {
        vec3 kd = mod(floor(vertPos.x / 5.0) + floor(vertPos.z / 5.0), 2.0) == 1.0 ? 
            vec3(1.0, 1.0, 1.0) : 
            vec3(0.0, 0.0, 0.0);
        gl_FragColor = vec4(clamp(kd * abs(dot(normalize(lightDir), normalize(normal))), 0., 1.), 1.0);
    }
