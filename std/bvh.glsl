// Generated for each #bvh variable. The shader adapter substitutes NAME
// throughout. Binding fields read the same tree as bvh() in the script.
uniform sampler2D wdl_field_NAME_points, wdl_field_NAME_boxes;
uniform usampler2D wdl_field_NAME_children, wdl_field_NAME_faces;
uniform int wdl_field_NAME_root;

vec3 NAME_point(sampler2D data, int index) {
    int width = textureSize(data, 0).x;
    vec3 point;
    for (int j = 0; j < 3; j++) {
        int k = index * 3 + j, texel = k / 4;
        point[j] = texelFetch(data, ivec2(texel % width, texel / width), 0)[k % 4];
    }
    return point;
}
uvec2 NAME_pair(usampler2D data, int index) {
    int width = textureSize(data, 0).x, texel = index / 2;
    uvec4 pair = texelFetch(data, ivec2(texel % width, texel / width), 0);
    return index % 2 == 0 ? pair.xy : pair.zw;
}

// Möller–Trumbore test. The determinant sign keeps both sides visible.
void NAME_triangle(int face, vec3 origin, vec3 ray, inout float limit, inout vec3 normal) {
    vec3 a = NAME_point(wdl_field_NAME_points, face * 3);
    vec3 ab = NAME_point(wdl_field_NAME_points, face * 3 + 1) - a;
    vec3 ac = NAME_point(wdl_field_NAME_points, face * 3 + 2) - a;
    vec3 h = cross(ray, ac), s = origin - a, q = cross(s, ab);
    float det = dot(ab, h);
    if (abs(det) < 1e-5) return;
    float inv = 1.0 / det, u = inv * dot(s, h), v = inv * dot(ray, q);
    if (u < 0.0 || u > 1.0 || v < 0.0 || u + v > 1.0) return;
    float t = inv * dot(ac, q);
    if (t > 1e-5 && t < limit) {
        limit = t;
        normal = normalize(cross(ab, ac));
    }
}

// Returns maxDistance on a miss. The balanced tree contains at most 32
// levels for any point list whose offsets fit in a signed 32-bit integer.
float NAME(vec3 origin, vec3 ray, float maxDistance, out vec3 normal) {
    int stack[32];
    int count = 0;
    normal = vec3(0);
    if (wdl_field_NAME_root >= 0) stack[count++] = wdl_field_NAME_root;
    while (count > 0) {
        int node = stack[--count];
        vec3 a = (NAME_point(wdl_field_NAME_boxes, 2 * node) - origin) / ray;
        vec3 b = (NAME_point(wdl_field_NAME_boxes, 2 * node + 1) - origin) / ray;
        vec3 lo = min(a, b), hi = max(a, b);
        float nearT = max(max(lo.x, lo.y), lo.z), farT = min(min(hi.x, hi.y), hi.z);
        if (!(nearT < farT && farT > 0.0)) continue;
        uvec2 kids = NAME_pair(wdl_field_NAME_children, node);
        if (kids.x == 4294967295) {
            int face = int(NAME_pair(wdl_field_NAME_faces, node).y);
            NAME_triangle(face, origin, ray, maxDistance, normal);
        } else {
            stack[count++] = int(kids.x);
            stack[count++] = int(kids.y);
        }
    }
    return maxDistance;
}
