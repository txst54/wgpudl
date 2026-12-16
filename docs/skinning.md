# Pose a robot

A mesh is the visible surface. A skeleton is a tree of joints. Turning a shoulder also moves its descendants, including the elbow and hand. **Skinning** is the calculation that tells each surface vertex how much to follow each joint.

The playground already serves [robot.dae](../examples/robot.dae). If you run this locally, put the model beside your script. It contains the mesh, rest pose, bone hierarchy and a set of weights per vertex.

## 1. See the skeleton before the skin

```gpu
canvas(800, 600, clear: #ebeae6, title: "Skinning")
let model = rig("robot.dae"), cam = camera(eye: (1.4, .55, -6), target: (0, -.42, 0))
let selected = -1
PICK_RADIUS := .05
TURN_STEP := .1
ORBIT_STEP := .05
MOVE_STEP := .1
BONE := (.12, .22, .8)
ACTIVE := (1, .23, .04)

fn rotateBy(q: vec4, p: vec3) -> vec3 = p + 2 * cross(cross(p, q.xyz) - q.w * p, q.xyz)
fn bonePoint(pos: vec3, boneIndex: float) -> vec3
  return model.position[boneIndex] + rotateBy(model.rotation[boneIndex], pos)
fn boneColor(boneIndex: float) -> vec3 = ACTIVE if round(boneIndex) == selected else BONE
```

```preview
draw model.skeleton with bonePoint, boneColor, depth: false
```

[Run step 1](https://clintwang.com/wgpudl?lesson=skinning&step=1)

You should see lines in the shape of a standing figure. Each segment has a `boneIndex` attribute. A point on the line starts in the bone’s local coordinates. `rotateBy` turns it with the current orientation and adding the joint position moves it into world space. The active camera projects the result.

A quaternion is four numbers representing a rotation. Start by treating `rotateBy(q, point)` as a way to apply that rotation. `model.position` and `model.rotation` contain the current world transforms for all joints.

## 2. Pick and turn a bone

```gpu
fn ray() -> vec3 = normalize(cam.ray(mouse.ndc))
on hover: selected = model.pick(cam.eye, ray(), PICK_RADIUS)
on press left: selected = model.pick(cam.eye, ray(), PICK_RADIUS)

fn across(v: vec3) -> vec3 = normalize(v - cam.back * dot(v, cam.back))
fn turn(bone: int) -> void
  let joint = model.position[bone], aim = ray()
  let closest = cam.eye + aim * dot(joint - cam.eye, aim)
  let a = across(model.endpoint[bone] - joint), b = across(closest - joint)
  let angle = acos(clamp(dot(a, b), -1, 1)) * sign(dot(cross(a, b), cam.back))
  model.rotate(bone, quat(cam.back, clamp(angle, -TURN_STEP, TURN_STEP)))
on drag
  let way = normalize(cam.up * mouse.dy - cam.right * mouse.dx)
  if mouse.button == "right": cam.dolly(sign(way.y) * MOVE_STEP)
  else if selected >= 0: turn(selected)
  else: cam.orbit(cross(cam.back, way), ORBIT_STEP)
```

```preview
draw model.skeleton with bonePoint, boneColor, depth: false
```

[Run step 2](https://clintwang.com/wgpudl?lesson=skinning&step=2)

Hover over an arm. The pointer specifies a 2D location, so many points in 3D could be under it. `mouse.ndc` maps the canvas center to (0, 0), with positive y upward. `cam.ray` starts from the eye and points through that location. `pick` finds the closest bone within the picking radius or returns −1. Picking on press keeps the choice stable while you drag.

To turn the bone, compare its direction to the pointer direction around the joint. `across` removes the component toward the viewer. The dot product gives the cosine of the angle between the two remaining directions. The cross product tells which way to turn. Clamp the angular change and let the rig propagate it to children. Try grabbing the upper arm, then the forearm. Drag empty space to orbit instead.

## 3. Give the skeleton a surface

```gpu
CLAY := (.75, .76, .77)
SUN := (-.6, .85, -.6)
AMBIENT := .46
fn skin(rigged: Rig, offset: vec3 = (0, 0, 0)) -> Mesh
  let m = rigged.mesh, joints = rigged.position, rotations = rigged.rotation
  let bind = fill(m.count, vec3(0)), points = fill(m.count, vec3(0)), normals = fill(m.count, vec3(0))
  gpu for i in m.count
    let w = m.skinWeights[i]
    bind[i] = w.x * m.v0[i] + w.y * m.v1[i] + w.z * m.v2[i] + w.w * m.v3[i]
  gpu for i in m.count
    let ids = m.skinIndices[i], weights = m.skinWeights[i], real = vec4(0), dual = vec4(0)
    for k in 4
      let j = ids[k], q = rotations[j], t = joints[j] + offset
      if dot(q, rotations[ids.x]) < 0: q = -q
      real += q * weights[k]
      dual += .5 * (q.w * t + cross(t, q.xyz), -dot(t, q.xyz)) * weights[k]
    let mag = length(real)
    real /= mag; dual /= mag
    let p = bind[i], shift = 2 * (cross(real.xyz, dual.xyz) + real.w * dual.xyz - dual.w * real.xyz)
    points[i] = p + 2 * cross(real.xyz, cross(real.xyz, p) + real.w * p) + shift
    normals[i] = normalize(rotateBy(real, m.normal[i]))
  return mesh(points, normal: normals, uv: m.uv)
```

`skin` is a host function that launches two compute jobs. A `gpu for` gives one invocation to each index. The ordinary `for k in 4` inside it runs four iterations **within one vertex**. The first job reconstructs the resting point. The second computes the posed point and normal. Each invocation writes only its own index.

Consider a vertex weighted .75 to an upper arm and .25 to a forearm. A rigid attachment to just the upper arm would leave a sharp seam. Instead, the second job blends the transforms using both weights.

- `ids` tells us which joints to read. `weights` says how much each influences this vertex.
- `real` accumulates rotation. `dual` encodes translation together with rotation. This pair is called a dual quaternion.
- Two opposite quaternion signs represent the same orientation. Align signs before adding, or equal contributions could cancel.
- Normalize the blend, recover its translation as `shift`, and transform the resting point. A surface normal is a direction, so give it the rotation alone.

```gpu
fn shade(normal: vec3) -> vec3
  let light = max(0, dot(normalize(normal), unit(SUN)))
  return CLAY * mix(AMBIENT, 1, light)
```

```preview
draw skin(model) with shade
```

[Run step 3](https://clintwang.com/wgpudl?lesson=skinning&step=3)

The gray robot should now cover the skeleton. Drag the same arm. The selection still works because picking uses the rig independently of what you draw. The dot product in `shade` measures how directly the surface faces the light.

## 4. Overlay the controls

```gpu
fn roll(angle: float) -> void
  if selected >= 0
    let axis = normalize(model.endpoint[selected] - model.position[selected])
    model.rotate(selected, quat(axis, angle))
  else: cam.rotate(cam.back, -angle)
on key "left": roll(-TURN_STEP)
on key "right": roll(TURN_STEP)
on key "w": cam.pan(-cam.back, MOVE_STEP)
on key "s": cam.pan(cam.back, MOVE_STEP)
on key "a": cam.pan(-cam.right, MOVE_STEP)
on key "d": cam.pan(cam.right, MOVE_STEP)
on key "up": cam.pan(cam.up, MOVE_STEP)
on key "down": cam.pan(-cam.up, MOVE_STEP)
on key "r"
  model = rig("robot.dae")
  selected = -1
  cam.reset()

draw skin(model) with shade
draw model.skeleton with bonePoint, boneColor, depth: false
```

[Run step 4](https://clintwang.com/wgpudl?lesson=skinning&step=4)

Draw the body first. Then disable the depth test for the lines so a bone remains visible through the body. Remove `depth: false` to see why it matters. Hover a bone and use the arrow keys to twist around its own axis. Press R to reload the resting pose and reset the camera.

[Open the finished example](https://clintwang.com/wgpudl?example=skinning) · [Read the commented source](../examples/skinning.gpu)
