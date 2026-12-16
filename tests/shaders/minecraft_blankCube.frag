
    precision mediump float;

    uniform vec4 uLightPos;
    
    varying vec4 normal;
    varying vec4 wsPos;
    varying vec4 cubeOffset;
    varying vec2 uv;
    varying float cubeType;
    
    float random (in vec2 pt, in float seed) {
        return fract(sin( (seed + dot(pt.xy, vec2(12.9898,78.233))))*43758.5453123);
    }
    
    vec2 unit_vec(in vec2 xy, in float seed) {
        float theta = 6.28318530718*random(xy, seed);
        return vec2(cos(theta), sin(theta));
    }
    
    float smoothmix(float a0, float a1, float w) {
        return (a1 - a0) * (3.0 - w * 2.0) * w * w + a0;
    }
    
    float perlin(in float seed, in vec2 uv, in int grid) {
        float u = uv.x * float(grid);
        float v = uv.y * float(grid);
        vec2 scaled_uv = vec2(u, v);
        float u_frac = u - floor(u);
        float v_frac = v - floor(v);
        // points
        vec2 ap = vec2(floor(u), floor(v));
        vec2 bp = vec2(ceil(u), floor(v));
        vec2 cp = vec2(ceil(u), ceil(v));
        vec2 dp = vec2(floor(u), ceil(v));
        // vectors
        vec2 a = unit_vec(ap, seed);
        vec2 b = unit_vec(bp, seed);
        vec2 c = unit_vec(cp, seed);
        vec2 d = unit_vec(dp, seed);
        // vectors_
        vec2 a_ = scaled_uv-ap;
        vec2 b_ = scaled_uv-bp;
        vec2 c_ = scaled_uv-cp;
        vec2 d_ = scaled_uv-dp;
        // bilinear interp float o = (1.0-v) * ((1.0-u) * dot(a, a_) + u * dot(b, b_)) + v * ((1.0-u) * dot(d, d_) + u * dot(c, c_));
        float o = smoothmix(smoothmix(dot(a, a_), dot(b, b_), u_frac), smoothmix(dot(d, d_), dot(c, c_), u_frac), v_frac);
        return o;
    }
    
    float noise_color_val(float color, float ratio, float coeff) {
        return ((ratio * color * coeff) + ((1.0-ratio) * color)) / 255.0;
    }
    
    vec3 noise_color_texture(float r, float g, float b, float ratio, float coeff) {
        // ratio that perlin coeff can affect
        return vec3(
            noise_color_val(r, ratio, coeff), 
            noise_color_val(g, ratio, coeff), 
            noise_color_val(b, ratio, coeff)
        );
    }
    
    void main() {
        float coeff = 1.0;
        if (abs(cubeType - 0.0) < 0.1) {
            coeff = 0.75 * perlin(cubeOffset.x + cubeOffset.y * 31.0 + cubeOffset.z * 71.0, uv, 4) + 
            0.25 * perlin(cubeOffset.x + cubeOffset.y * 31.0 + cubeOffset.z * 71.0, uv, 8);
            // 0.125 * perlin(cubeOffset.x + cubeOffset.y * 31.0 + cubeOffset.z * 71.0, uv, 8);
        }
        if (abs(cubeType - 1.0) < 0.1) {
            coeff = perlin(cubeOffset.x + cubeOffset.y * 31.0 + cubeOffset.z * 71.0, uv, 2);
            // 0.375 * perlin(cubeOffset.x + cubeOffset.y * 31.0 + cubeOffset.z * 71.0, uv, 4) + 
            // 0.125 * perlin(cubeOffset.x + cubeOffset.y * 31.0 + cubeOffset.z * 71.0, uv, 8);
        }
        if (abs(cubeType - 2.0) < 0.1) {
            coeff = 0.5 * perlin(cubeOffset.x + cubeOffset.y * 31.0 + cubeOffset.z * 71.0, uv, 2) + 
            0.375 * perlin(cubeOffset.x + cubeOffset.y * 31.0 + cubeOffset.z * 71.0, uv, 4) + 
            0.125 * perlin(cubeOffset.x + cubeOffset.y * 31.0 + cubeOffset.z * 71.0, uv, 8);
        }
        // float coeff = 1.0;
        vec3 kd = abs(cubeType - 0.0) < 0.1 ? 
            noise_color_texture(64.0, 172.0, 49.0, 0.05, coeff) : 
            abs(cubeType - 1.0) < 0.1 ? 
            noise_color_texture(156.0, 156.0, 156.0, 0.05, coeff) : 
            noise_color_texture(255.0, 255.0, 255.0, 0.05, coeff);
        vec3 ka = vec3(coeff * 0.1, coeff * 0.1, coeff * 0.1);

        /* Compute light fall off */
        vec4 lightDirection = uLightPos - wsPos;
        float dot_nl = dot(normalize(lightDirection), normalize(normal));
	    dot_nl = clamp(dot_nl, 0.3, 1.0);
	
        gl_FragColor = vec4(clamp(ka + dot_nl * kd, 0.0, 1.0), 1.0);
    }
