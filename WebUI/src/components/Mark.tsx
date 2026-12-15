/** Brand mark: the Entrelinhas glyph without its tile (assets/brand/icone). The two
 *  lines take the text colour, the bars the brand red. Under 32px it uses the
 *  small icon's three thicker bars, as the brand kit asks. */
export function Mark({ size = 18 }: { size?: number }) {
  const red = "#E5484D";
  if (size < 32) {
    return (
      <svg width={size} height={size} viewBox="18 20 84 80" aria-hidden="true">
        <rect x="22" y="24" width="76" height="10" rx="5" fill="currentColor" />
        <rect x="22" y="86" width="50" height="10" rx="5" fill="currentColor" />
        <rect x="28" y="50" width="16" height="20" rx="8" fill={red} />
        <rect x="52" y="40" width="16" height="40" rx="8" fill={red} />
        <rect x="76" y="50" width="16" height="20" rx="8" fill={red} />
      </svg>
    );
  }
  return (
    <svg width={size} height={size} viewBox="-4 -6 80 89" aria-hidden="true">
      <rect x="0" y="0" width="72" height="8" rx="4" fill="currentColor" />
      <rect x="0" y="69" width="48" height="8" rx="4" fill="currentColor" />
      <rect x="0" y="30.5" width="12" height="16" rx="6" fill={red} />
      <rect x="20" y="18.5" width="12" height="40" rx="6" fill={red} />
      <rect x="40" y="25.5" width="12" height="26" rx="6" fill={red} />
      <rect x="60" y="31.5" width="12" height="14" rx="6" fill={red} />
    </svg>
  );
}

/** How lit outer ring `ri` (1-based; 0 is the centre dot) is at `level` (0–1).
 *  Ring starts are spread over the first 60% of the range with overlapping
 *  ramps, so ordinary conversation reaches the outer ring without clipping. */
export function ringLevel(level: number, ri: number, ringCount: number): number {
  const outer = Math.max(1, ringCount - 1);
  const start = ((ri - 1) / outer) * 0.6;
  const span = 0.4;
  return Math.max(0, Math.min(1, (level - start) / span));
}

/** The listening hole: rings light from the inside out in crisp white with the voice level (0–1). */
export function Hole({ level, size = 56, active }: { level: number; size?: number; active?: boolean }) {
  const clamped = Math.max(0, Math.min(1, level));
  const lit = Boolean(active || clamped > 0.03);
  const dots: { x: number; y: number; r: number; alpha: number; on: boolean }[] = [];
  // Under 40px the four fine rings turn to mush; use three rings with bigger dots.
  const rings: readonly (readonly [number, number, number])[] = size < 40
    ? [[0, 1, 4], [12, 6, 3], [20, 10, 2.6]]
    : [[0, 1, 2], [8, 6, 1.25], [14, 12, 1.25], [20, 18, 1.25]];
  rings.forEach(([ring, n, r], ri) => {
    let alpha = 0.13;
    let on = false;
    if (lit) {
      if (ri === 0) {
        alpha = 0.96;
        on = true;
      } else {
        const p = ringLevel(clamped, ri, rings.length);
        alpha = 0.18 + p * 0.78;
        on = p > 0.05;
      }
    }
    for (let k = 0; k < n; k++) {
      const a = (k / n) * Math.PI * 2 - Math.PI / 2;
      dots.push({ x: 28 + ring * Math.cos(a), y: 28 + ring * Math.sin(a), r, alpha, on });
    }
  });
  return (
    <div className={"hole" + (lit ? " hearing" : "")} style={{ width: size, height: size }}>
      <svg viewBox="0 0 56 56">
        {dots.map((d, i) => (
          <circle key={i} cx={d.x} cy={d.y} r={d.r}
            fill={`rgba(255,255,255,${d.alpha.toFixed(2)})`}
            style={{ transition: d.on ? "fill .08s ease-out" : "fill .22s ease-out" }} />
        ))}
      </svg>
    </div>
  );
}
