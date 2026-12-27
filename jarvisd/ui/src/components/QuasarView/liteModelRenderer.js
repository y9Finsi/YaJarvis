// MIT: zero-dependency procedural 3D Canvas renderer for Yandex Station Lite (1st gen, YNDX-00025).
// Geometry, proportions and palette reconstructed from bridge/cmd/quasar-web/static/model-studio.js.
// No Three.js / STL / LED glow effects.

const PALETTE = {
  purple: "#6a3fe6",
  yellow: "#f0c43a",
  green: "#59b96d",
  pink: "#ec2c7c",
  red: "#d9473f",
  beige: "#d8c6ab",
};

function hexToRgb(hex) {
  const n = parseInt(hex.slice(1), 16);
  return [(n >> 16) & 255, (n >> 8) & 255, n & 255];
}

function clamp(v, min, max) {
  return v < min ? min : v > max ? max : v;
}

function norm3(x, y, z) {
  const l = Math.hypot(x, y, z) || 1;
  return [x / l, y / l, z / l];
}

function dot3(a, b) {
  return a[0] * b[0] + a[1] * b[1] + a[2] * b[2];
}

function shadeColor(base, normal, roughness = 0.9) {
  const key = norm3(-140, 220, 180);
  const fill = norm3(160, 80, -100);
  const hemi = normal[1] * 0.5 + 0.5;
  const k = Math.max(0, dot3(normal, key));
  const f = Math.max(0, dot3(normal, fill));
  const lum = clamp(0.32 + hemi * 0.24 + k * (0.58 - roughness * 0.08) + f * 0.20, 0.14, 1.18);
  return [
    clamp(Math.round(base[0] * lum), 0, 255),
    clamp(Math.round(base[1] * lum), 0, 255),
    clamp(Math.round(base[2] * lum), 0, 255),
  ];
}

function rgbStr(c) {
  return `rgb(${c[0]},${c[1]},${c[2]})`;
}

// Camera orbit projection (right-handed Y-up, center at 0,0,0).
function makeProjector(yaw, pitch, width, height) {
  const cy = Math.cos(yaw), sy = Math.sin(yaw);
  const cp = Math.cos(pitch), sp = Math.sin(pitch);
  const dist = 248;
  const fov = Math.min(width, height) * 2.15;
  const cx = width * 0.5;
  const cyScreen = height * 0.52;

  return {
    normal(nx, ny, nz) {
      const rx = nx * cy + nz * sy;
      const rz0 = -nx * sy + nz * cy;
      const ry = ny * cp - rz0 * sp;
      const rz = ny * sp + rz0 * cp;
      return [rx, ry, rz];
    },
    point(x, y, z) {
      const rx = x * cy + z * sy;
      const rz0 = -x * sy + z * cy;
      const ry = y * cp - rz0 * sp;
      const rz = nyShift(y, rz0, sp, cp);
      const scale = fov / (dist - rz);
      return [cx + rx * scale, cyScreen - ry * scale, rz, scale];
    },
    fov,
  };
}

function nyShift(y, rz0, sp, cp) {
  return y * sp + rz0 * cp;
}

export function mountLiteModel(container, canvas, initialPrefs) {
  const ctx = canvas.getContext("2d");
  if (!ctx) throw new Error("Canvas 2D unavailable");

  const reduceMotion = typeof matchMedia === "function" && matchMedia("(prefers-reduced-motion: reduce)").matches;
  const coarsePointer = typeof matchMedia === "function" && matchMedia("(hover: none) and (pointer: coarse)").matches;

  // Match camera.position.set(60, 115, 215) angle from model-studio.js
  const HOME_YAW = 0.27;
  const HOME_PITCH = 0.48;

  let yaw = HOME_YAW;
  let pitch = HOME_PITCH;
  let targetYaw = HOME_YAW;
  let targetPitch = HOME_PITCH;
  let colorHex = PALETTE[initialPrefs?.color] || PALETTE.purple;
  let autoRotate = Boolean(initialPrefs?.autoRotate) && !reduceMotion;
  let dirty = true;
  let visible = true;
  let alive = true;
  let rafId = 0;
  let dragging = false;
  let lastX = 0;
  let lastY = 0;
  let lastTs = 0;

  let width = 259;
  let height = 247;

  function resize() {
    const rect = container.getBoundingClientRect();
    const w = Math.max(120, Math.round(rect.width || 259));
    const h = Math.max(120, Math.round(rect.height || 247));
    const dpr = Math.min(window.devicePixelRatio || 1, 2);
    width = w;
    height = h;
    if (canvas.width !== Math.round(w * dpr) || canvas.height !== Math.round(h * dpr)) {
      canvas.width = Math.round(w * dpr);
      canvas.height = Math.round(h * dpr);
    }
    ctx.setTransform(dpr, 0, 0, dpr, 0, 0);
    dirty = true;
  }

  // Geometry constants matching model-studio.js (radius 44, fabric -16..28, base -28..-16)
  const R = 44;
  const Y_TOP = 28;
  const Y_SPLIT = -16;
  const Y_BOT = -28;
  const SEG = 64;
  const BASE_RINGS = [
    [Y_BOT, 38.6],
    [-27.3, 40.2],
    [-25.0, 42.0],
    [-20.5, 43.3],
    [Y_SPLIT, 43.7],
  ];

  function draw() {
    ctx.clearRect(0, 0, width, height);
    const bodyRgb = hexToRgb(colorHex);
    const baseDark = [24, 25, 29];
    const baseRib = [56, 58, 66];
    const proj = makeProjector(yaw, pitch, width, height);

    const drawQuad = (pts, fill) => {
      ctx.beginPath();
      ctx.moveTo(pts[0][0], pts[0][1]);
      ctx.lineTo(pts[1][0], pts[1][1]);
      ctx.lineTo(pts[2][0], pts[2][1]);
      ctx.lineTo(pts[3][0], pts[3][1]);
      ctx.closePath();
      ctx.fillStyle = fill;
      ctx.fill();
      ctx.strokeStyle = fill;
      ctx.lineWidth = 0.6;
      ctx.stroke();
    };

    // Subtle soft ground shadow under speaker (neutral dark, NO colored glow)
    const shCenter = proj.point(0, Y_BOT - 3, 0);
    const shRx = R * 0.96 * shCenter[3];
    const shRy = Math.max(4, shRx * Math.abs(Math.sin(pitch)) * 0.72);
    const sg = ctx.createRadialGradient(shCenter[0], shCenter[1], shRx * 0.1, shCenter[0], shCenter[1], shRx);
    sg.addColorStop(0, "rgba(0,0,0,0.46)");
    sg.addColorStop(1, "rgba(0,0,0,0)");
    ctx.fillStyle = sg;
    ctx.beginPath();
    ctx.ellipse(shCenter[0], shCenter[1], shRx * 1.05, shRy * 1.15, 0, 0, Math.PI * 2);
    ctx.fill();

    // 1. Bottom cap if tilted underneath
    const botNormalView = proj.normal(0, -1, 0);
    if (botNormalView[2] > 0) {
      ctx.beginPath();
      for (let i = 0; i <= SEG; i++) {
        const a = (i / SEG) * Math.PI * 2;
        const p = proj.point(Math.cos(a) * 38.6, Y_BOT, Math.sin(a) * 38.6);
        if (i === 0) ctx.moveTo(p[0], p[1]);
        else ctx.lineTo(p[0], p[1]);
      }
      ctx.closePath();
      ctx.fillStyle = "#121318";
      ctx.fill();
    }

    // 2. Ribbed black tapering base (22 slanted grooves x 3 repeat = 66 ribs visually)
    for (let r = 0; r < BASE_RINGS.length - 1; r++) {
      const [y0, r0] = BASE_RINGS[r];
      const [y1, r1] = BASE_RINGS[r + 1];
      const ny = -(r1 - r0) / (y1 - y0 || 1);
      const t = r / (BASE_RINGS.length - 1);
      const faces = [];
      for (let i = 0; i < SEG; i++) {
        const a0 = (i / SEG) * Math.PI * 2;
        const a1 = ((i + 1) / SEG) * Math.PI * 2;
        const am = (a0 + a1) * 0.5;
        const wn = norm3(Math.cos(am), ny, Math.sin(am));
        if (proj.normal(wn[0], wn[1], wn[2])[2] <= -0.08) continue;
        const groove = Math.sin((am + t * 0.16) * 66) > -0.35;
        const col = shadeColor(groove ? baseRib : baseDark, wn, 0.8);
        const pts = [
          proj.point(Math.cos(a0) * r0, y0, Math.sin(a0) * r0),
          proj.point(Math.cos(a1) * r0, y0, Math.sin(a1) * r0),
          proj.point(Math.cos(a1) * r1, y1, Math.sin(a1) * r1),
          proj.point(Math.cos(a0) * r1, y1, Math.sin(a0) * r1),
        ];
        const depth = (pts[0][2] + pts[1][2] + pts[2][2] + pts[3][2]) * 0.25;
        faces.push({ pts, depth, color: rgbStr(col) });
      }
      faces.sort((a, b) => a.depth - b.depth);
      for (const f of faces) drawQuad(f.pts, f.color);
    }

    // 3. Main fabric cylinder body
    const bodyFaces = [];
    for (let i = 0; i < SEG; i++) {
      const a0 = (i / SEG) * Math.PI * 2;
      const a1 = ((i + 1) / SEG) * Math.PI * 2;
      const am = (a0 + a1) * 0.5;
      const wn = [Math.cos(am), 0, Math.sin(am)];
      if (proj.normal(wn[0], wn[1], wn[2])[2] <= -0.08) continue;
      // Subtle vertical bevel shading near top edge for crisp Lite 1 silhouette
      const col = shadeColor(bodyRgb, wn, 0.92);
      const pts = [
        proj.point(Math.cos(a0) * R, Y_SPLIT, Math.sin(a0) * R),
        proj.point(Math.cos(a1) * R, Y_SPLIT, Math.sin(a1) * R),
        proj.point(Math.cos(a1) * R, Y_TOP, Math.sin(a1) * R),
        proj.point(Math.cos(a0) * R, Y_TOP, Math.sin(a0) * R),
      ];
      const depth = (pts[0][2] + pts[1][2] + pts[2][2] + pts[3][2]) * 0.25;
      bodyFaces.push({ pts, depth, color: rgbStr(col) });
    }
    bodyFaces.sort((a, b) => a.depth - b.depth);
    for (const f of bodyFaces) drawQuad(f.pts, f.color);

    // 4. Flat black side plate (angle ~0.62 rad from +Z as in model-studio.js)
    const tagAngle = 0.62;
    const tx = Math.sin(tagAngle), tz = Math.cos(tagAngle);
    if (proj.normal(tx, 0, tz)[2] > 0.05) {
      const px = Math.cos(tagAngle) * 5.2, pz = -Math.sin(tagAngle) * 5.2;
      const bx = tx * (R + 0.45), bz = tz * (R + 0.45);
      const pts = [
        proj.point(bx - px, -16.5, bz - pz),
        proj.point(bx + px, -16.5, bz + pz),
        proj.point(bx + px, -2.0, bz + pz),
        proj.point(bx - px, -2.0, bz - pz),
      ];
      drawQuad(pts, "#1a1b20");
    }

    // 5. Rear USB-C cutout decal (-Z side)
    if (proj.normal(0, 0, -1)[2] > 0.15) {
      const uPts = [
        proj.point(-4.2, -10.8, -(R + 0.2)),
        proj.point(4.2, -10.8, -(R + 0.2)),
        proj.point(4.2, -7.2, -(R + 0.2)),
        proj.point(-4.2, -7.2, -(R + 0.2)),
      ];
      drawQuad(uPts, "#18191e");
      ctx.strokeStyle = "#8a8a94";
      ctx.lineWidth = 1;
      ctx.beginPath();
      ctx.moveTo(uPts[0][0], uPts[0][1]);
      ctx.lineTo(uPts[1][0], uPts[1][1]);
      ctx.lineTo(uPts[2][0], uPts[2][1]);
      ctx.lineTo(uPts[3][0], uPts[3][1]);
      ctx.closePath();
      ctx.stroke();
    }

    // 6. Top cap with 72 angled decorative slots, 4 mic dots, buttons, neutral center dot
    if (proj.normal(0, 1, 0)[2] > -0.02) {
      const topCol = shadeColor(bodyRgb, [0, 1, 0], 0.88);
      ctx.beginPath();
      for (let i = 0; i <= SEG; i++) {
        const a = (i / SEG) * Math.PI * 2;
        const p = proj.point(Math.cos(a) * R, Y_TOP, Math.sin(a) * R);
        if (i === 0) ctx.moveTo(p[0], p[1]);
        else ctx.lineTo(p[0], p[1]);
      }
      ctx.closePath();
      ctx.fillStyle = rgbStr(topCol);
      ctx.fill();
      ctx.strokeStyle = "rgba(255,255,255,0.08)";
      ctx.lineWidth = 0.8;
      ctx.stroke();

      // 72 decorative angled oval slots at ring = 0.905
      ctx.strokeStyle = "rgba(20,10,40,0.36)";
      ctx.lineCap = "round";
      ctx.lineWidth = Math.max(1.1, proj.fov * 0.0033);
      for (let i = 0; i < 72; i++) {
        const a = (i / 72) * Math.PI * 2;
        const rx = Math.sin(a) * R * 0.905;
        const rz = -Math.cos(a) * R * 0.905;
        const dirA = a + 0.62;
        const dx = Math.sin(dirA) * 1.9;
        const dz = -Math.cos(dirA) * 1.9;
        const p0 = proj.point(rx - dx, Y_TOP + 0.05, rz - dz);
        const p1 = proj.point(rx + dx, Y_TOP + 0.05, rz + dz);
        ctx.beginPath();
        ctx.moveTo(p0[0], p0[1]);
        ctx.lineTo(p1[0], p1[1]);
        ctx.stroke();
      }

      // 4 diagonal mic holes
      ctx.fillStyle = "rgba(10,5,20,0.78)";
      for (const [mx, mz] of [[-1, -1], [1, -1], [-1, 1], [1, 1]]) {
        const p = proj.point(mx * R * 0.49, Y_TOP + 0.06, mz * R * 0.49);
        ctx.beginPath();
        ctx.arc(p[0], p[1], Math.max(1, 0.9 * p[3] * 0.8), 0, Math.PI * 2);
        ctx.fill();
      }

      // Subtle touch controls: − left, + right, pause bottom, muted mic top
      ctx.strokeStyle = "rgba(20,10,40,0.34)";
      ctx.lineWidth = Math.max(1.2, proj.fov * 0.0028);
      const k = R * 0.48;
      const line3 = (x0, z0, x1, z1) => {
        const p0 = proj.point(x0, Y_TOP + 0.08, z0);
        const p1 = proj.point(x1, Y_TOP + 0.08, z1);
        ctx.beginPath();
        ctx.moveTo(p0[0], p0[1]);
        ctx.lineTo(p1[0], p1[1]);
        ctx.stroke();
      };
      // − left
      line3(-k - 3.2, 0, -k + 3.2, 0);
      // + right
      line3(k - 3.2, 0, k + 3.2, 0);
      line3(k, -3.2, k, 3.2);
      // pause bottom
      line3(-1.3, k - 2.9, -1.3, k + 2.9);
      line3(1.3, k - 2.9, 1.3, k + 2.9);
      // mic icon top (simplified crisp outline + slash)
      line3(0, -k - 3.1, 0, -k + 1.2);
      line3(-2.1, -k + 2.2, 2.1, -k + 2.2);
      line3(-2.6, -k + 2.0, 2.6, -k - 2.8);

      // Neutral white center indicator circle (static, NO LED glow)
      ctx.beginPath();
      for (let i = 0; i <= 28; i++) {
        const a = (i / 28) * Math.PI * 2;
        const p = proj.point(Math.cos(a) * 6.8, Y_TOP + 0.1, Math.sin(a) * 6.8);
        if (i === 0) ctx.moveTo(p[0], p[1]);
        else ctx.lineTo(p[0], p[1]);
      }
      ctx.closePath();
      ctx.fillStyle = "#f2f2f6";
      ctx.fill();
      ctx.strokeStyle = "rgba(20,10,40,0.16)";
      ctx.lineWidth = 0.8;
      ctx.stroke();
    }
  }

  function frame(ts) {
    if (!alive) return;
    rafId = requestAnimationFrame(frame);
    if (document.hidden || !visible) {
      lastTs = ts;
      return;
    }
    const dt = lastTs ? Math.min(0.05, (ts - lastTs) / 1000) : 0.016;
    lastTs = ts;
    if (autoRotate && !dragging) {
      targetYaw += dt * 0.42;
      dirty = true;
    }
    const dy = targetYaw - yaw;
    const dp = targetPitch - pitch;
    if (Math.abs(dy) > 0.0005 || Math.abs(dp) > 0.0005) {
      yaw += dy * 0.18;
      pitch += dp * 0.18;
      dirty = true;
    }
    if (dirty) {
      draw();
      dirty = false;
    }
  }

  function onPointerDown(e) {
    if (coarsePointer) return;
    dragging = true;
    lastX = e.clientX;
    lastY = e.clientY;
    canvas.setPointerCapture?.(e.pointerId);
  }
  function onPointerMove(e) {
    if (!dragging) return;
    const dx = e.clientX - lastX;
    const dy = e.clientY - lastY;
    lastX = e.clientX;
    lastY = e.clientY;
    targetYaw -= dx * 0.012;
    targetPitch = clamp(targetPitch + dy * 0.01, -0.15, 1.38);
    dirty = true;
  }
  function onPointerUp(e) {
    if (!dragging) return;
    dragging = false;
    canvas.releasePointerCapture?.(e.pointerId);
  }
  function onDblClick() {
    if (coarsePointer) return;
    targetYaw = HOME_YAW;
    targetPitch = HOME_PITCH;
    dirty = true;
  }
  function onVisibility() {
    if (!document.hidden) dirty = true;
  }

  const ro = typeof ResizeObserver === "function" ? new ResizeObserver(resize) : null;
  ro?.observe(container);
  const io = typeof IntersectionObserver === "function"
    ? new IntersectionObserver((entries) => {
      visible = entries[0]?.isIntersecting ?? true;
      if (visible) dirty = true;
    })
    : null;
  io?.observe(container);

  if (!coarsePointer) {
    canvas.addEventListener("pointerdown", onPointerDown);
    canvas.addEventListener("pointermove", onPointerMove);
    canvas.addEventListener("pointerup", onPointerUp);
    canvas.addEventListener("pointercancel", onPointerUp);
    canvas.addEventListener("dblclick", onDblClick);
  }
  document.addEventListener("visibilitychange", onVisibility);

  resize();
  draw();
  rafId = requestAnimationFrame(frame);

  return {
    update(prefs) {
      colorHex = PALETTE[prefs?.color] || PALETTE.purple;
      autoRotate = Boolean(prefs?.autoRotate) && !reduceMotion;
      dirty = true;
    },
    reset() {
      targetYaw = HOME_YAW;
      targetPitch = HOME_PITCH;
      dirty = true;
    },
    destroy() {
      alive = false;
      cancelAnimationFrame(rafId);
      ro?.disconnect();
      io?.disconnect();
      canvas.removeEventListener("pointerdown", onPointerDown);
      canvas.removeEventListener("pointermove", onPointerMove);
      canvas.removeEventListener("pointerup", onPointerUp);
      canvas.removeEventListener("pointercancel", onPointerUp);
      canvas.removeEventListener("dblclick", onDblClick);
      document.removeEventListener("visibilitychange", onVisibility);
    },
  };
}
