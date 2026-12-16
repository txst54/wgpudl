#version 300 es
precision highp float;
precision highp usampler2D;

uniform vec3 uEye, uRay00, uRay01, uRay10, uRay11;
uniform vec2 uRes;
uniform float uTime;
uniform mat4 uViewMatPrev;
uniform mat4 uProjMatPrev;
in vec3 initialRay;// float
uniform sampler2D uSceneAllVertices;
uniform sampler2D uSceneBoundingBoxes;
// int
uniform usampler2D uSceneChildIndices;
uniform usampler2D uSceneMeshIndices;
uniform int uSceneTextureSize;
uniform int uSceneNumFaces;
uniform int uSceneRootIdx;

#define HAS_TRIMESH 1
#define USING_BVH 1
#define BVH_TEXTURE_SIZE 8

// previous state data
uniform sampler2D uDirectReservoirData1;
uniform sampler2D uDirectReservoirData2;
uniform sampler2D uIndirectReservoirData1;
uniform sampler2D uIndirectReservoirData2;
uniform sampler2D uDepthMap;
uniform sampler2D uNormalMap;

layout(location = 0) out vec4 out_DirectReservoirData1;
layout(location = 1) out vec4 out_DirectReservoirData2;
layout(location = 2) out vec4 out_IndirectReservoirData1;
layout(location = 3) out vec4 out_IndirectReservoirData2;
layout(location = 4) out vec4 out_DepthMap;
layout(location = 5) out vec4 out_NormalMap;

#define NB_BSDF 1
#define NB_LIGHT 1vec3 roomCubeMin = vec3(-3.0, -3.0, -3.0);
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
#define INFINITY 10000.0;float intersectSphere(vec3 origin, vec3 ray, vec3 sphereCenter, float sphereRadius) {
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
}
struct BoundingBox {
    vec3 min;
    vec3 max;
};

bool rayIntersectTriangle(vec3 rayOrigin, vec3 rayDir, vec3 v0, vec3 v1, vec3 v2, out float t, out float u, out float v) {
    const float EPSILON = 1e-5;

    vec3 edge1 = v1 - v0;
    vec3 edge2 = v2 - v0;

    vec3 h = cross(rayDir, edge2);
    float a = dot(edge1, h);

    if (abs(a) < EPSILON) {
        return false; // Ray is parallel to triangle
    }

    float f = 1.0 / a;
    vec3 s = rayOrigin - v0;
    u = f * dot(s, h);
    if (u < 0.0 || u > 1.0) {
        return false;
    }

    vec3 q = cross(s, edge1);
    v = f * dot(rayDir, q);
    if (v < 0.0 || u + v > 1.0) {
        return false;
    }

    t = f * dot(edge2, q);
    return t > EPSILON; // Only return true if intersection is in front of ray origin
}

vec3 getTextureFloatVector(sampler2D sceneTexture, int i) {
    int expanded_idx = i * 3;
    vec3 vector_out;
    for (int j = 0; j < 3; j++) {
        int curr_idx = int(expanded_idx + j);
        int texture_idx = int(curr_idx / 4);
        int vector_idx = int(curr_idx % 4);
        int LOD = 0;
        vec4 vector = texelFetch(sceneTexture,
        ivec2(texture_idx % uSceneTextureSize, texture_idx / uSceneTextureSize), LOD);
        vector_out[j] = vector[vector_idx];
    }
    return vector_out;
}

BoundingBox getTextureBBox(sampler2D sceneBoundingBoxes, int i) {
    int expanded_idx = i * 2; // 2 vec3
    BoundingBox bbox_out;
    bbox_out.min = getTextureFloatVector(sceneBoundingBoxes, expanded_idx);
    bbox_out.max = getTextureFloatVector(sceneBoundingBoxes, expanded_idx+1);
    return bbox_out;
}

uvec2 getTextureIndices(usampler2D sceneIndices, int i) {
    int expanded_idx = i * 2;
    uvec2 indices_out;
    int texture_idx = expanded_idx / 4;
    int LOD = 0;
    uvec4 vector = texelFetch(sceneIndices, ivec2(texture_idx % uSceneTextureSize, texture_idx / uSceneTextureSize), LOD);
    if (expanded_idx % 4 == 0) {
        indices_out = vector.rg;
    } else {
        indices_out = vector.ba;
    }
    return indices_out;
}

float intersectBVH(vec3 origin, vec3 ray, sampler2D sceneAllVertices,
sampler2D sceneBoundingBoxes, usampler2D sceneChildIndices, usampler2D sceneMeshIndices,
int sceneRootIdx, out vec3 normal) {

    const int MAX_STACK_SIZE = 64; // Reduced for better performance
    int stack[MAX_STACK_SIZE];
    int stackPtr = 0;

    float closestT = INFINITY; // Use large finite number instead of INFINITY
    normal = vec3(0.0);

    // Push root onto stack
    stack[stackPtr++] = sceneRootIdx;

    while (stackPtr > 0 && stackPtr < MAX_STACK_SIZE) {
        // Pop from stack
        int nodeIdx = stack[--stackPtr];

        BoundingBox bbox = getTextureBBox(sceneBoundingBoxes, nodeIdx);

        // Test ray against bounding box
        if (!intersectBoundingBox(origin, ray, bbox.min, bbox.max)) {
            continue;
        }

        uvec2 childIndices = getTextureIndices(sceneChildIndices, nodeIdx);

        // Check if this is a leaf node
        if (childIndices.x == uint(4294967295) && childIndices.y == uint(4294967295)) {
            // Leaf node - test triangle intersection
            uvec2 meshIndices = getTextureIndices(sceneMeshIndices, nodeIdx);
            int meshIdx = int(meshIndices.x);
            int faceIdx = int(meshIndices.y);

            vec3 v0 = getTextureFloatVector(sceneAllVertices, faceIdx * 3);
            vec3 v1 = getTextureFloatVector(sceneAllVertices, faceIdx * 3 + 1);
            vec3 v2 = getTextureFloatVector(sceneAllVertices, faceIdx * 3 + 2);

            float t, u, v;
            if (rayIntersectTriangle(origin, ray, v0, v1, v2, t, u, v)) {
                if (t < closestT) {
                    closestT = t;
                    // vec3 n = getTextureFloatVector(sceneAllNormals, faceIdx);
                    // normal = normalize(n);
                    vec3 edge1 = v1 - v0;
                    vec3 edge2 = v2 - v0;
                    normal = normalize(cross(edge1, edge2));
                }
            }
        } else {
            if (stackPtr < MAX_STACK_SIZE - 2) {
                // Ensure we have space to push children onto the stack
                if (childIndices.x != uint(4294967295)) {
                    stack[stackPtr++] = int(childIndices.x);
                }
                if (childIndices.y != uint(4294967295)) {
                    stack[stackPtr++] = int(childIndices.y);
                }
            }
        }
    }

    return closestT; // Return -1 for no intersection
}

float intersectBruteForce(vec3 origin, vec3 ray, sampler2D sceneAllVertices, sampler2D sceneAllNormals, out vec3 normal) {
    float t = INFINITY;
    normal = vec3(0.0); // Default normal in case no intersection is found
    for (int i = 0; i < uSceneNumFaces; i++) {
        vec3 v0 = getTextureFloatVector(sceneAllVertices, i * 3);
        vec3 v1 = getTextureFloatVector(sceneAllVertices, i * 3 + 1);
        vec3 v2 = getTextureFloatVector(sceneAllVertices, i * 3 + 2);
        float u, v;
        float t_curr;
        if (rayIntersectTriangle(origin, ray, v0, v1, v2, t_curr, u, v)) {
            if (t_curr < t) {
                t = t_curr;
                // normal = normalize(abs(getTextureFloatVector(uSceneAllNormals, i)));
                normal = vec3(0, 0, 1);
            }
        }
    }
    return t;
}

// BVH Accelerated Intersection
float intersectTrimesh(vec3 origin, vec3 ray, out vec3 normal) {
    float t;
    #if USING_BVH
    return intersectBVH(origin, ray, uSceneAllVertices, uSceneBoundingBoxes,
        uSceneChildIndices, uSceneMeshIndices, uSceneRootIdx, normal);
    #else
    // return intersectBruteForce(origin, ray, sceneAllVertices, sceneAllNormals, normal);
    #endif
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
}
struct ReSTIR_Reservoir {
    vec3 Y;      // light direction or position
    float W_Y;   // selected sample weight
    float p_hat;
    float w_sum; // total weight of all candidates
    float c;    //sample count
    float t; //geometry info
};

ReSTIR_Reservoir initializeReservoir() {
    ReSTIR_Reservoir r;
    r.Y = vec3(0.0);
    r.W_Y = 0.0;
    r.w_sum = 0.0;

    return r;
}

ReSTIR_Reservoir unpackReservoir(vec4 data1, vec4 data2) {
    ReSTIR_Reservoir r;
    r.Y = data1.rgb;        // using .rgb for vec3
    r.p_hat = data1.a;
    r.W_Y = data2.r;
    r.w_sum = data2.g;
    r.t = data2.b;
    r.c = data2.a;
    return r;
}

vec4 packReservoir1(ReSTIR_Reservoir r) {
    return vec4(r.Y, r.p_hat);
}

vec4 packReservoir2(ReSTIR_Reservoir r) {
    return vec4(r.W_Y, r.w_sum, r.t, r.c); // zero pad unused values
}
struct ReSTIRGI_Reservoir {
    vec3 Y;      // sample position (x2)
    float W_Y;   // selected sample weight
    vec3 L;     // indirect light contribution
    float c;    //sample count
};

ReSTIRGI_Reservoir initializeReservoirGI() {
    ReSTIRGI_Reservoir r;
    r.Y = vec3(0.0);
    r.W_Y = 0.0;
    r.L = vec3(0.0);
    r.c = 0.0;

    return r;
}

ReSTIRGI_Reservoir unpackReservoirGI(vec4 data1, vec4 data2) {
    ReSTIRGI_Reservoir r;
    r.Y = data1.rgb;        // using .rgb for vec3
    r.W_Y = data1.a;
    r.L = data2.rgb;        // using .rgb for vec3
    r.c = data2.a;
    return r;
}

vec4 packReservoirGI1(ReSTIRGI_Reservoir r) {
    return vec4(r.Y, r.W_Y);
}

vec4 packReservoirGI2(ReSTIRGI_Reservoir r) {
    return vec4(r.L, r.c); // zero pad unused values
}

ReSTIR_Reservoir reservoirGIToDI(ReSTIRGI_Reservoir r_in) {
    ReSTIR_Reservoir r;
    r.Y = r_in.Y;
    r.W_Y = r_in.W_Y;
    r.p_hat = dot(r_in.L, vec3(0.3086, 0.6094, 0.0820));
    r.w_sum = 0.0; // w_sum is not used in GI
    r.t = 0.0; // t is not used in GI
    r.c = r.c; // c is the sample count
    return r;
}

float luminance(vec3 contrib) {
    return dot(contrib, vec3(0.3086, 0.6094, 0.0820));
}float random(vec3 scale, float seed) {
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
float evaluate_target_function_at_center(vec3 light_sample, Isect isect, vec3 brdf) {
    vec3 sample_direction = normalize(light_sample - isect.position);
    Isect light_isect = intersect(sample_direction, isect.position);
    float visibility = light_isect.isLight ? 1.0 : 0.0;
    float ndotr = dot(isect.normal, sample_direction);
    vec3 contribution = brdf * abs(ndotr) * visibility;
    return dot(contribution, vec3(0.3086, 0.6094, 0.0820));
}vec3 evaluateRadianceAtCenterGI(ReSTIRGI_Reservoir r, Isect isect, vec3 brdf) {
    vec3 nextRay = normalize(r.Y - isect.position);
    float ndotr = dot(isect.normal, nextRay);
    float pdfCosine = pdfCosineWeighted(nextRay, isect.normal);
    vec3 throughputMultiplier = brdf * ndotr / pdfCosine;
    return r.L * throughputMultiplier;
}

float evaluateTargetFunctionAtCenterGI(ReSTIRGI_Reservoir r, Isect isect, vec3 brdf) {
    vec3 radiance = evaluateRadianceAtCenterGI(r, isect, brdf);
    return luminance(radiance);
}vec2 getPrevUV(Isect isect) {
    vec4 pWorld = vec4(isect.position, 1.0);
    vec4 clip_prev = uProjMatPrev * uViewMatPrev * pWorld;
    if (clip_prev.w < epsilon) {
        return vec2(-1.0); // invalid UV
    }
    vec3 ndc_prev = clip_prev.xyz / clip_prev.w;
    return ndc_prev.xy * 0.5 + 0.5; // convert to [0, 1] range
}


ReSTIR_Reservoir getTemporalNeighborFromTexture(Isect isectCenter,
    sampler2D reservoirData1, sampler2D reservoirData2, sampler2D depthMap, sampler2D normalMap) {
    ReSTIR_Reservoir r = initializeReservoir();
    vec2 uv_prev = getPrevUV(isectCenter);
    if (uv_prev.x < 0.0 || uv_prev.x >= 1.0 || uv_prev.y < 0.0 || uv_prev.y >= 1.0) {
        return r;
    }

    // fetch temporal neighbor
    vec4 uReservoirData1Vec = texture(reservoirData1, uv_prev);
    vec4 uReservoirData2Vec = texture(reservoirData2, uv_prev);
    vec4 candidatePosition = texture(depthMap, uv_prev);
    vec4 candidateNormal = texture(uNormalMap, uv_prev);
    ReSTIR_Reservoir r_prev = unpackReservoir(uReservoirData1Vec, uReservoirData2Vec);

    if (r_prev.W_Y < epsilon ||
        length(candidatePosition.xyz - isectCenter.position) > epsilon ||
        dot(candidateNormal.xyz, isectCenter.normal) < (1.0 - epsilon)
    ) {
        return r;
    }

    return r_prev;
}

ReSTIRGI_Reservoir getTemporalNeighborFromTextureGI(Isect isectCenter,
    sampler2D reservoirData1, sampler2D reservoirData2, sampler2D depthMap) {
    ReSTIRGI_Reservoir r = initializeReservoirGI();
    vec2 uv_prev = getPrevUV(isectCenter);
    if (uv_prev.x < 0.0 || uv_prev.x >= 1.0 || uv_prev.y < 0.0 || uv_prev.y >= 1.0) {
        return r;
    }

    // fetch temporal neighbor
    vec4 uReservoirData1Vec = texture(reservoirData1, uv_prev);
    vec4 uReservoirData2Vec = texture(reservoirData2, uv_prev);
    vec4 candidatePosition = texture(depthMap, uv_prev);
    ReSTIRGI_Reservoir r_prev = unpackReservoirGI(uReservoirData1Vec, uReservoirData2Vec);

    if (r_prev.W_Y < epsilon || length(candidatePosition.xyz - isectCenter.position) > epsilon) {
        return r;
    }

    return r_prev;
}

ReSTIR_Reservoir resample_temporal_base(ReSTIR_Reservoir r_current, ReSTIR_Reservoir r_prev, Isect isectCenter, float seed, float neighborTargetFunctionAtCenter, out bool acceptCurrent) {
    ReSTIR_Reservoir r_out = initializeReservoir();
    float misWeight;
    float reservoirWeight;
    float reservoirStrategy;
    vec3 centerBrdf = isectCenter.albedo / PI;
    float centerTargetFunctionAtCenter = r_current.p_hat;

    ReSTIR_Reservoir[2] reservoirs = ReSTIR_Reservoir[2](r_prev, r_current);
    float[2] targetFunctions = float[2](neighborTargetFunctionAtCenter, centerTargetFunctionAtCenter);
    acceptCurrent = false;
    for (int i = 0; i < 2; i++) {
        if (targetFunctions[i] < epsilon) {
            continue;
        }
        // resample initial candidates
        misWeight = reservoirs[i].c * targetFunctions[i] / (r_prev.c * neighborTargetFunctionAtCenter + r_current.c * centerTargetFunctionAtCenter);
        reservoirWeight = misWeight * targetFunctions[i] * reservoirs[i].W_Y;
        r_out.w_sum += reservoirWeight;
        r_out.c += reservoirs[i].c;
        reservoirStrategy = random(vec3(67.71, 31.91, 83.17), seed + float(i));
        if (reservoirStrategy < reservoirWeight / r_out.w_sum) {
            r_out.p_hat = targetFunctions[i];
            r_out.Y = reservoirs[i].Y;
            r_out.t = reservoirs[i].t;
            acceptCurrent = i == 1; // accept the current reservoir if it's the second one (center)
        }
    }

    r_out.W_Y = r_out.w_sum / r_out.p_hat;
    return r_out;
}

ReSTIR_Reservoir resample_temporal(ReSTIR_Reservoir r_current, ReSTIR_Reservoir r_prev, Isect isectCenter, float seed) {
    bool acceptCurrent;
    vec3 centerBrdf = isectCenter.albedo / PI;
    float neighborTargetFunctionAtCenter = evaluate_target_function_at_center(r_prev.Y, isectCenter, centerBrdf);
    return resample_temporal_base(r_current, r_prev, isectCenter, seed, neighborTargetFunctionAtCenter, acceptCurrent);
}

ReSTIRGI_Reservoir resample_temporalGI(ReSTIRGI_Reservoir r_current, ReSTIRGI_Reservoir r_prev, Isect isectCenter, float seed) {
    bool acceptCurrent;
    vec3 brdf = isectCenter.albedo / PI;
    float neighborTargetFunctionAtCenter = evaluateTargetFunctionAtCenterGI(r_prev, isectCenter, brdf);
    ReSTIRGI_Reservoir r_out_gi = initializeReservoirGI();
    ReSTIR_Reservoir r_out = resample_temporal_base(reservoirGIToDI(r_current), reservoirGIToDI(r_prev),
        isectCenter, seed, neighborTargetFunctionAtCenter, acceptCurrent);
    if (acceptCurrent) {
        r_out_gi = r_current;
    } else {
        r_out_gi = r_prev;
    }
    r_out_gi.W_Y = r_out.W_Y;
    return r_out_gi;
}ReSTIR_Reservoir sample_lights_ris(ReSTIR_Reservoir r_in, Isect isect, vec3 ray, int nb_bsdf, int nb_light, float seed) {
    ReSTIR_Reservoir r = r_in;
    int M = nb_bsdf + nb_light;
    vec3 nextOrigin = isect.position + isect.normal * epsilon;
    float baseSeed = hashValue(float(M) * 23.0 + 79.0) + seed;

    for (int candidate = 0; candidate < M; candidate++) {
        vec3 next_ray = ray;
        vec3 light_sample;
        float cBaseSeed = baseSeed * 17.51 + hashValue(float(candidate)) * 119.73;

        float reservoirWeight = 0.0;
        bool usedCosine = candidate < NB_BSDF;
        if (usedCosine) {
            next_ray = cosineWeightedDirection(cBaseSeed + 11.37, isect.normal);
            // is bsdf so need to check if ray ends at light
            Isect next_isect = intersect(next_ray, nextOrigin);
            if (!next_isect.isLight) {
                continue;
            }
            light_sample = next_isect.position;
        } else {
            light_sample = uniformSpherePos(isect.position, cBaseSeed + 23.57, light, lightSize);
            next_ray = normalize(light_sample - isect.position);
        }

        float pdfCosine = pdfCosineWeighted(next_ray, isect.normal);
        float pdfLight = pdfUniformSphere(next_ray, isect.position);

        float pdfA = usedCosine? pdfCosine : pdfLight;
        float pdfB = usedCosine? pdfLight : pdfCosine;
        float nbPdfA = float(usedCosine ? NB_BSDF : NB_LIGHT);
        float nbPdfB = float(usedCosine ? NB_LIGHT : NB_BSDF);
        float misWeight = balanceHeuristic(pdfA, nbPdfA, pdfB, nbPdfB);

        float pdfX = max(epsilon, usedCosine ? pdfCosine : pdfLight);

        vec3 brdf = isect.albedo / PI;
        float ndotr = dot(isect.normal, next_ray);
        float pHat = evaluate_target_function_at_center(light_sample, isect, brdf);

        if (ndotr <= epsilon || pHat <= epsilon || pdfX <= epsilon) {
            continue;
        }

        reservoirWeight = misWeight * pHat / pdfX;
        r.w_sum += reservoirWeight;
        float reservoirStrategy = random(vec3(1.0), cBaseSeed + 7.23);
        if (reservoirStrategy < reservoirWeight / r.w_sum) {
            r.p_hat = pHat;
            r.Y = light_sample;
            r.t = isect.t;
        }
    }

    if (r.w_sum > 0.0) {
        r.W_Y = r.w_sum / max(r.p_hat, epsilon);
    }
    r.c = 1.0;
    return r;
}
ReSTIR_Reservoir getTemporalNeighborDI(Isect isectCenter, ReSTIR_Reservoir r_current,
    sampler2D reservoirData1, sampler2D reservoirData2, sampler2D depthMap, sampler2D normalMap) {
    ReSTIR_Reservoir temporalNeighbor = getTemporalNeighborFromTexture(isectCenter,
        reservoirData1, reservoirData2, depthMap, normalMap);
    ReSTIR_Reservoir defaultReservoir = initializeReservoir();
    if (temporalNeighbor.W_Y < epsilon) {
        return defaultReservoir;
    }
    vec3 lightDir = normalize(temporalNeighbor.Y - isectCenter.position);
    vec3 rayOrigin = isectCenter.position + isectCenter.normal * epsilon;
    Isect visibilityCheck = intersect(lightDir, rayOrigin);

    // If we dont hit the light there is occlusion
    bool occlusionCheck = !visibilityCheck.isLight || abs(r_current.t - temporalNeighbor.t) > 0.1 * r_current.t;
    if (occlusionCheck) {
        return defaultReservoir;
    }
    return temporalNeighbor;
}

ReSTIR_Reservoir sampleLightsTemporalDI(vec3 ray, float seed, Isect isectCenter,
    sampler2D reservoirData1, sampler2D reservoirData2, sampler2D depthMap, sampler2D normalMap) {
    ReSTIR_Reservoir r_in = initializeReservoir();
    ReSTIR_Reservoir r_current = sample_lights_ris(r_in, isectCenter, ray, NB_BSDF, NB_LIGHT, seed);
    ReSTIR_Reservoir r_prev = getTemporalNeighborDI(isectCenter, r_current,
        reservoirData1, reservoirData2, depthMap, normalMap);

    if (r_prev.W_Y < epsilon) {
        return r_current;
    }

    ReSTIR_Reservoir r_out = resample_temporal(r_current, r_prev, isectCenter, seed);
    return r_out;
}ReSTIRGI_Reservoir getTemporalNeighborGI(Isect isectCenter,
    sampler2D reservoirData1, sampler2D reservoirData2, sampler2D depthMap) {
    ReSTIRGI_Reservoir temporalNeighbor = getTemporalNeighborFromTextureGI(isectCenter, reservoirData1, reservoirData2, depthMap);
    ReSTIRGI_Reservoir defaultReservoir = initializeReservoirGI();
    if (temporalNeighbor.W_Y < epsilon) {
        return defaultReservoir;
    }
    vec3 rayDir = normalize(temporalNeighbor.Y - isectCenter.position);
    float rayDist = length(temporalNeighbor.Y - isectCenter.position);
    vec3 rayOrigin = isectCenter.position + isectCenter.normal * epsilon;
    Isect visibilityCheck = intersect(rayDir, rayOrigin);

    // if we dont hit the sample spot, there is occlusion
    if (abs(length(visibilityCheck.position - temporalNeighbor.Y) - rayDist) > 0.1 * rayDist) {
        return defaultReservoir;
    }
    return temporalNeighbor;
}

ReSTIRGI_Reservoir samplePath(vec3 ray, float seed, Isect isectCenter) {
    ReSTIRGI_Reservoir r = initializeReservoirGI();
    ReSTIRGI_Reservoir defaultReservoir = initializeReservoirGI();
    ReSTIR_Reservoir r_RIS = initializeReservoir();
    vec3 colorMask = vec3(1.0);
    vec3 accumulatedColor = vec3(0.0);
    vec3 directLight = vec3(0.0);
    vec3 origin = uEye;

    float timeEntropy = hashValue(uTime);
    vec2 uv = gl_FragCoord.xy / uRes;
    float russian_roulette_prob = 1.0;
    float pdfX = 0.0;
    for (int bounce = 0; bounce < 16; bounce++) {
        float roulette = random(vec3(hashValue(36.7539*float(bounce)), hashValue(50.3658*float(bounce)), hashValue(306.2759*float(bounce))), dot(gl_FragCoord.xy, vec2(12.9898, 78.233)) + uTime * 17.13 + float(bounce) * 91.71);
        if (roulette >= russian_roulette_prob) {
            break;
        }
        colorMask /= russian_roulette_prob;

        Isect isect;
        if (bounce == 0) isect = isectCenter;
        else isect = intersect(ray, origin);

        if (isect.t == infinity) {
            break;
        }

        if (bounce == 1) {
            r.Y = isect.position;
        }

        vec3 nextOrigin = isect.position + isect.normal * epsilon;
        float baseSeed = hashValue(float(bounce) * 51.19 + 79.0) + seed;

        if (bounce > 0) {
            // simulate direct lighting for our path (bounce > 0)
            r_RIS = initializeReservoir();
            r_RIS = sample_lights_ris(r_RIS, isect, ray, NB_BSDF, NB_LIGHT, baseSeed);

            if (r_RIS.w_sum > 0.0) {
                vec3 brdf = isect.albedo / PI;
                vec3 sample_direction = normalize(r_RIS.Y - isect.position);
                float ndotr = dot(isect.normal, sample_direction);
                directLight = LIGHTCOLOR * brdf * abs(ndotr) * r_RIS.W_Y;
                accumulatedColor += colorMask * directLight;
            }
        }
        vec3 nextRay = cosineWeightedDirection(baseSeed, isect.normal);
        float pdfCosine = pdfCosineWeighted(nextRay, isect.normal);
        if (bounce == 0) {
            pdfX = pdfCosine;
        }
        float ndotr = dot(isect.normal, nextRay);
        if (ndotr <= 0.0 || pdfCosine <= epsilon) break;
        vec3 brdf = isect.albedo / PI;
        if (bounce > 0) {
            colorMask *= brdf * ndotr / pdfCosine;
        }

        // Russian Roulette Termination
        float throughput_max_element = max(max(colorMask.x, colorMask.y), colorMask.z);

        russian_roulette_prob = min(throughput_max_element, 1.0);
        origin = nextOrigin;
        ray = nextRay;
    }
    r.L = accumulatedColor;
    if (pdfX < epsilon || dot(r.L, vec3(1.0, 1.0, 1.0)) < epsilon) {
        return defaultReservoir;
    }
    // r.t = isectCenter.t;
    r.c = 1.0;
    r.W_Y = 1.0; // w_sum = p_hat/pdfX, W_Y = w_sum / p_hat = p_hat/pdfX/p_hat = pdfX
    return r;
}

ReSTIRGI_Reservoir sampleLightsTemporalGI(vec3 ray, float seed, Isect isectCenter,
    sampler2D reservoirData1, sampler2D reservoirData2, sampler2D depthMap) {
    ReSTIRGI_Reservoir r_current = samplePath(ray, seed, isectCenter);
    ReSTIRGI_Reservoir r_prev = getTemporalNeighborGI(isectCenter, reservoirData1, reservoirData2, depthMap);

    if (r_prev.W_Y < epsilon) {
        return r_current;
    }

    ReSTIRGI_Reservoir r_out = resample_temporalGI(r_current, r_prev, isectCenter, seed);
    return r_out;
}

void main() {
    vec3 ray = normalize(initialRay);
    float timeEntropy = hashValue(uTime);
    float seed = hashCoords(gl_FragCoord.xy + timeEntropy * vec2(1.0, -1.0));

    Isect isect = intersect(ray, uEye);
    ReSTIR_Reservoir r_direct = sampleLightsTemporalDI(ray, seed, isect,
        uDirectReservoirData1, uDirectReservoirData2, uDepthMap, uNormalMap);
    out_DirectReservoirData1 = packReservoir1(r_direct);
    out_DirectReservoirData2 = packReservoir2(r_direct);
    ReSTIRGI_Reservoir r_indirect = sampleLightsTemporalGI(ray, seed, isect,
        uIndirectReservoirData1, uIndirectReservoirData2, uDepthMap);
    out_DepthMap = vec4(isect.position, 0.0);
    out_NormalMap = vec4(isect.normal, 0.0);
    out_IndirectReservoirData1 = packReservoirGI1(r_indirect);
    out_IndirectReservoirData2 = packReservoirGI2(r_indirect);
}

