#version 300 es
precision highp float;

uniform vec3 uEye;
uniform float uTime;
in vec3 initialRay;

uniform sampler2D uTexture;
uniform float uTextureWeight;
uniform vec2 uRes;vec3 roomCubeMin = vec3(-3.0, -3.0, -3.0);
vec3 roomCubeMax = vec3(3.0, 3.0, 3.0);
vec3 wallCubeMax = vec3(10.0, 5.0, 1.0);
vec3 wallCubeMin = vec3(0.0, -10.0, -1.0);
vec3 sphereCenter = vec3(-3.0, -7.0, -3.0);
float sphereRadius = 3.0;
vec3 light = vec3(0.0, 2.0, 0.0);
float lightIntensity = 1.0;
float infinity = 10000.0;
float epsilon = 0.00001;
float lightSize = 0.5;
float maxBounces = 100.0;
vec3 ReSTIR_lightEmission = vec3(0.5); // Light intensity/color
#define PI 3.14159265359
#define LIGHTCOLOR vec3(16.86, 10.76, 8.2)*0.15
#define WHITECOLOR vec3(.7295, .7355, .729)*0.7
#define GREENCOLOR vec3(.117, .5125, .115)*0.7
#define REDCOLOR vec3(.711, .0555, .062)*0.7
#define INFINITY 10000.0;float random(vec3 scale, float seed) {
    return fract(sin(dot(gl_FragCoord.xyz + seed, scale)) * 43758.5453 + seed);
}

float hashCoords(vec2 p) {
    return fract(sin(dot(p, vec2(127.1, 311.7))) * 43758.5453);
}

float hashValue(float p) {
    return fract(sin(p * 43758.5453) * 43758.5453);
}

float rand(vec2 co, float seed) {
    return fract(sin(dot(co.xy + seed, vec2(12.9898, 78.233))) * 43758.5453);
}

vec3 uniformlyRandomDirection(float seed) {
    float u = random(vec3(12.9898, 78.233, 151.7182), seed);
    float v = random(vec3(63.7264, 10.873, 623.6736), seed);
    float z = 1.0 - 2.0 * u;
    float r = sqrt(1.0 - z * z);
    float angle = 6.283185307179586 * v;
    return vec3(r * cos(angle), r * sin(angle), z);
}

vec3 uniformlyRandomVector(float seed) {
    return uniformlyRandomDirection(seed) * sqrt(random(vec3(36.7539, 50.3658, 306.2759), seed));
}

// https://rh8liuqy.github.io/Uniform_Disk.html
vec2 uniformlyRandomDisk(float seed, int radius) {
    float u = random(vec3(12.9898, 78.233, 151.7182), seed);
    float v = random(vec3(63.7264, 10.873, 623.6736), seed + 1.0);
    float x = float(radius) * sqrt(u) * cos(2.0 * PI * u);
    float y = float(radius) * sqrt(v) * sin(2.0 * PI * v);
    return vec2(x, y);
}vec2 intersectCube(vec3 origin, vec3 ray, vec3 cubeMin, vec3 cubeMax) {
    vec3 tMin = (cubeMin - origin) / ray;
    vec3 tMax = (cubeMax - origin) / ray;
    vec3 t1 = min(tMin, tMax);
    vec3 t2 = max(tMin, tMax);
    float tNear = max(max(t1.x, t1.y), t1.z);
    float tFar = min(min(t2.x, t2.y), t2.z);
    return vec2(tNear, tFar);
}

bool intersectBoundingBox(vec3 origin, vec3 ray, vec3 cubeMin, vec3 cubeMax) {
    vec2 t = intersectCube(origin, ray, cubeMin, cubeMax);
    // near < far
    return t.x < t.y && t.y > 0.0;
}

vec3 normalForCube(vec3 hit, vec3 cubeMin, vec3 cubeMax) {
    if (hit.x < cubeMin.x + epsilon)
    return vec3(-1.0, 0.0, 0.0);
    else if (hit.x > cubeMax.x - epsilon)
    return vec3(1.0, 0.0, 0.0);
    else if (hit.y < cubeMin.y + epsilon)
    return vec3(0.0, -1.0, 0.0);
    else if (hit.y > cubeMax.y - epsilon)
    return vec3(0.0, 1.0, 0.0);
    else if (hit.z < cubeMin.z + epsilon)
    return vec3(0.0, 0.0, -1.0);
    else
    return vec3(0.0, 0.0, 1.0);
}float intersectSphere(vec3 origin, vec3 ray, vec3 sphereCenter, float sphereRadius) {
    vec3 toSphere = origin - sphereCenter;
    float a = dot(ray, ray);
    float b = 2.0 * dot(toSphere, ray);
    float c = dot(toSphere, toSphere) - sphereRadius*sphereRadius;
    float discriminant = b*b - 4.0*a*c;
    if(discriminant > 0.0) {
        float t = (-b - sqrt(discriminant)) / (2.0 * a);
        if(t > 0.0) return t;
    }
    return infinity;
}

vec3 normalForSphere(vec3 hit, vec3 sphereCenter, float sphereRadius) {
    return (hit - sphereCenter) / sphereRadius;
}struct Isect {
    float t; // Distance along the ray
    vec3 position;
    vec3 normal;
    vec3 albedo; // Simplified material color
    bool isLight; // Is the hit surface a light source?
    // vec3 emission; // Light emission color
    float pdf; // PDF of sampling this hit (e.g., light sampling PDF)
};

Isect intersect(vec3 ray, vec3 origin) {
    Isect isect;
    ray = normalize(ray);
    vec2 tRoom = intersectCube(origin, ray, roomCubeMin, roomCubeMax);
    // float tSphere = intersectSphere(origin, ray, sphereCenter, sphereRadius);
    float tLight = intersectSphere(origin, ray, light, lightSize);
    // vec2 tWall = intersectCube(origin, ray, wallCubeMin, wallCubeMax);
    #ifdef HAS_TRIMESH
    vec3 nObj = vec3(0.0, 0.0, 0.0);
    float tObj = intersectTrimesh(origin, ray, nObj);
    // float tObj = INFINITY;
    // float tObj = intersectBruteForce(origin, ray, uSceneAllVertices, nObj);
    #endif
    float t = infinity;
     if (tRoom.x < tRoom.y) t = tRoom.y;
//     if (tWall.x < tWall.y && tWall.x > epsilon && tWall.x < t) t = tWall.x;
//     if (tSphere < t) t = tSphere;
    if (tLight < t) t = tLight;
    #ifdef HAS_TRIMESH
    if (tObj < t) t = tObj;
    #endif

    isect.t = t;
    isect.albedo = WHITECOLOR;
    isect.position = origin + ray * t;
    // float specularHighlight = 0.0;

    if (t == infinity) {
        return isect;
    }

    if (t == tRoom.y) {
        isect.normal = -normalForCube(isect.position, roomCubeMin, roomCubeMax);
        if(isect.position.x < -2.9999) isect.albedo = GREENCOLOR;
        else if(isect.position.x > 2.9999) isect.albedo = REDCOLOR;
    } /*else if (t == tWall.x) {
        isect.normal = normalForCube(isect.position, wallCubeMin, wallCubeMax);
        isect.albedo = WHITECOLOR; // Wall color
    } else if (t == tSphere) {
        isect.normal = normalForSphere(isect.position, sphereCenter, sphereRadius);
    } */else if (t == tLight) {
        isect.normal = normalForSphere(isect.position, light, lightSize);
        isect.isLight = true;
    } else {
        #ifdef HAS_TRIMESH
        isect.normal = nObj;
        #else
        isect.normal = vec3(0.0, 0.0, 0.0); // Default normal if no intersection
        #endif
    }
    return isect;
}vec3 cosineWeightedDirection(float seed, vec3 normal) {
    // Simple cosine-weighted random direction
    float u = random(vec3(12.9898, 78.233, 151.7182), seed);
    float v = random(vec3(63.7264, 10.873, 623.6736), seed);
    float r = sqrt(u);
    float angle = 6.28318530718 * v;
    vec3 sdir, tdir;
    if (abs(normal.x) < .5) {
        sdir = cross(normal, vec3(1,0,0));
    } else {
        sdir = cross(normal, vec3(0,1,0));
    }
    tdir = cross(normal, sdir);
    return normalize(r*cos(angle)*sdir + r*sin(angle)*tdir + sqrt(1.-u)*normal);
}

vec3 uniformSpherePos(vec3 origin, float seed, vec3 center, float radius) {
    float u = random(vec3(12.9898, 78.233, 151.7182), seed);
    float v = random(vec3(63.7264, 10.873, 623.6736), seed);
    float theta = 2.0 * PI * u;
    float phi = acos(2.0 * v - 1.0);
    vec3 lightPoint = center + radius * vec3(cos(theta) * sin(phi), sin(theta) * sin(phi), cos(phi));
    return lightPoint;
}

vec3 uniformSphereDirection(vec3 origin, float seed, vec3 center, float radius) {
    vec3 lightPoint = uniformSpherePos(origin, seed, center, radius);
    return normalize(lightPoint - origin);
}

float pdfCosineWeighted(vec3 direction, vec3 normal) {
    float cosTheta = dot(direction, normal);
    if (cosTheta <= 0.0) return epsilon;
    return cosTheta / PI;
}

float pdfUniformSphere(vec3 direction, vec3 origin) {
    Isect isect = intersect(direction, origin);
    if (isect.isLight) {
        vec3 fromLightDir = -direction;
        float dist2 = dot(fromLightDir, fromLightDir);
        fromLightDir = normalize(fromLightDir);
        vec3 lightNormal = normalize(isect.position - light);
        float cosAtLight = clamp(dot(lightNormal, fromLightDir), 0., 1.);
        if (cosAtLight < epsilon || dist2 < epsilon) return epsilon;
        float surfaceArea = 4.0 * PI * lightSize * lightSize;
        float pdfArea = 1.0 / surfaceArea;
        // Conversion factor from area to solid angle pdf is cos(theta)/dist2 and you divide by conversion factor
        float pArea =  pdfArea * dist2 / cosAtLight;
        return pArea;
    }
    return epsilon;
}

float shadow(vec3 origin, vec3 ray, vec3 sphereCenter, float sphereRadius) {
    float t = intersectSphere(origin, ray, sphereCenter, sphereRadius);
    if (t < 1.0) return 0.0;
    return 1.0;
}

float balanceHeuristic(float pdf_a, float nb_pdf_a, float pdf_b, float nb_pdf_b) {
    return pdf_a / (nb_pdf_a * pdf_a + nb_pdf_b * pdf_b + epsilon);
}


out vec4 fragColor;

void main() {
    vec3 texColor = texture(uTexture, gl_FragCoord.xy / uRes).rgb;
    fragColor = vec4(texColor, 1.0);
}
