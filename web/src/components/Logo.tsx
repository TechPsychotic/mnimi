import { useId } from "react";

// Italic μ (U+00B5) outline from Noto Serif Italic (SIL OFL 1.1), normalised
// to a 100×100 box. Regenerate with the script described in docs/BRAND.md.
export const MU_PATH = "M27.96 92.00L27.96 92.00Q24.93 92.00 22.92 90.27Q20.92 88.54 20.92 84.21L20.92 84.21Q20.92 79.88 22.44 74.09Q23.95 68.29 26.22 60.39Q28.50 52.49 30.77 41.66L30.77 41.66L37.91 8.00L48.09 8.00L40.95 41.88Q40.73 43.07 40.40 44.86Q40.08 46.64 39.92 48.48Q39.76 50.32 39.76 51.84L39.76 51.84Q39.76 55.20 41.49 57.69Q43.22 60.18 47.66 60.18L47.66 60.18Q50.58 60.18 53.12 58.93Q55.67 57.69 57.72 55.36Q59.78 53.03 61.30 49.78Q62.81 46.54 63.57 42.64L63.57 42.64L70.93 8.00L81.11 8.00L72.45 48.48Q72.01 50.54 71.58 52.92Q71.15 55.30 71.15 56.82L71.15 56.82Q71.15 58.44 72.01 59.36Q72.88 60.28 74.29 60.28L74.29 60.28Q75.69 60.28 77.26 59.74Q78.83 59.20 80.24 58.44L80.24 58.44L82.08 62.12Q79.91 63.53 76.61 65.32Q73.31 67.10 69.52 67.10L69.52 67.10Q66.93 67.10 65.14 65.80Q63.35 64.51 62.43 62.12Q61.51 59.74 61.40 56.71L61.40 56.71L60.86 56.71Q57.51 61.47 53.83 64.29Q50.15 67.10 45.17 67.10L45.17 67.10Q40.73 67.10 37.59 65.43Q34.45 63.75 32.94 60.72L32.94 60.72Q32.50 63.21 32.07 65.53Q31.64 67.86 31.42 69.92Q31.20 71.97 31.20 73.81L31.20 73.81Q31.20 76.20 31.74 78.04Q32.29 79.88 33.64 81.01Q34.99 82.15 37.16 82.58L37.16 82.58Q36.83 85.72 35.53 87.83Q34.23 89.94 32.29 90.97Q30.34 92.00 27.96 92.00";

/** Champagne-platinum gradient: bright crown, one soft horizon band, warm base. */
function Platinum({ id }: { id: string }) {
  return (
    <linearGradient id={id} x1="24" y1="6" x2="70" y2="96" gradientUnits="userSpaceOnUse">
      <stop offset="0" stopColor="#fffdf8" />
      <stop offset=".36" stopColor="#d8d3c8" />
      <stop offset=".53" stopColor="#8f897e" />
      <stop offset=".62" stopColor="#ece8df" />
      <stop offset="1" stopColor="#aaa598" />
    </linearGradient>
  );
}

/** The mark: a single italic μ in platinum. `tile` = matte app-icon square. */
export function Logo({ size = 28, tile = false }: { size?: number; tile?: boolean }) {
  const id = "mu" + useId().replace(/:/g, "");
  return (
    <svg width={size} height={size} viewBox="0 0 100 100" aria-label="mními" role="img" className="logo">
      <defs>
        <Platinum id={id} />
      </defs>
      {tile ? (
        <>
          <rect width="100" height="100" rx="23" fill="#0b0b0e" />
          <rect x=".5" y=".5" width="99" height="99" rx="22.5" fill="none" stroke="rgba(255,255,255,.08)" />
          <g transform="translate(11 11) scale(.78)">
            <path fill={`url(#${id})`} stroke={`url(#${id})`} strokeWidth="1.2" strokeLinejoin="round" d={MU_PATH} />
          </g>
        </>
      ) : (
        <path fill={`url(#${id})`} d={MU_PATH} />
      )}
    </svg>
  );
}

export function Wordmark({ size = 22 }: { size?: number }) {
  return (
    <span className="wordmark" style={{ fontSize: size * 0.72 }}>
      <Logo size={size} />
      <span>mními</span>
    </span>
  );
}
