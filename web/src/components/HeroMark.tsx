import { LiquidMetal } from "@paper-design/shaders-react";
import { Logo } from "./Logo";

/** Sign-in hero: the μ rendered as slow liquid metal (paper-design/shaders),
 * masked by the static mark. Static mark for reduced motion. */
export function HeroMark({ size = 96 }: { size?: number }) {
  if (matchMedia("(prefers-reduced-motion: reduce)").matches) return <Logo size={size} />;
  return (
    <div style={{ width: size, height: size }} aria-label="mními" role="img">
      <LiquidMetal
        image="/mu-mark.svg"
        colorBack="#00000000"
        colorTint="#dfe8ff"
        shape="none"
        repetition={2.2}
        softness={0.15}
        shiftRed={0.12}
        shiftBlue={0.12}
        distortion={0.06}
        contour={0.35}
        angle={70}
        speed={0.5}
        scale={1}
        fit="contain"
        style={{ width: size, height: size }}
      />
    </div>
  );
}
