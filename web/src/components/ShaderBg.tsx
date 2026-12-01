// ruucm/shadergradient wallpaper (three.js + r3f), lazy-loaded.
// lightType "3d" only: the "env" presets fetch HDR maps from a CDN, and mními
// stays on the LAN.
import { ShaderGradient, ShaderGradientCanvas } from "@shadergradient/react";

// Dev aid (npm run dev): ?sg=<shadergradient.co query string> overrides the props below.
// Dev builds only: a query could switch to lightType=env, which fetches HDRs from a CDN.
const override = import.meta.env.DEV ? new URLSearchParams(location.search).get("sg") : null;

export default function ShaderBg({ still, lowPower }: { still: boolean; lowPower: boolean }) {
  if (override) {
    return (
      <ShaderGradientCanvas className="bg-shader" style={{ position: "absolute", inset: 0 }} pointerEvents="none" lazyLoad={false}>
        <ShaderGradient control="query" urlString={`https://www.shadergradient.co/customize?${override}`} />
      </ShaderGradientCanvas>
    );
  }
  return (
    <ShaderGradientCanvas
      className="bg-shader"
      style={{ position: "absolute", inset: 0 }}
      pixelDensity={lowPower ? 0.6 : 1}
      fov={45}
      pointerEvents="none"
      lazyLoad={false}
      powerPreference={lowPower ? "low-power" : "high-performance"}
    >
      <ShaderGradient
        control="props"
        type="sphere"
        animate={still ? "off" : "on"}
        uTime={0}
        uSpeed={0.1}
        uStrength={0.6}
        uDensity={0.9}
        uFrequency={5.5}
        uAmplitude={2.4}
        positionX={-0.1}
        positionY={0}
        positionZ={0}
        rotationX={0}
        rotationY={130}
        rotationZ={70}
        color1="#2a5cff"
        color2="#0b8f65"
        color3="#02040a"
        reflection={0.4}
        cAzimuthAngle={0}
        cPolarAngle={140}
        cDistance={7.1}
        cameraZoom={15}
        lightType="3d"
        brightness={1.05}
        grain="off"
      />
    </ShaderGradientCanvas>
  );
}
