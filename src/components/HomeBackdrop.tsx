import { GlassFallback } from "./GlassFallback";
import { useEffect, useState, type ComponentType } from "react";
import type { AeroShardsProps } from "./reactbits/AeroShards";

export function HomeBackdrop() {
  const [Shards, setShards] = useState<ComponentType<AeroShardsProps> | null>(null);
  const [failed, setFailed] = useState(false);

  useEffect(() => {
    if (!("gpu" in navigator)) return;
    const reduced = matchMedia("(prefers-reduced-motion: reduce)");
    let cancelled = false;
    function sync() {
      if (reduced.matches) {
        setShards(null);
        return;
      }
      import("./reactbits/AeroShards")
        .then((mod) => {
          if (!cancelled && !reduced.matches) setShards(() => mod.default);
        })
        .catch(() => {
          if (!cancelled) setFailed(true);
        });
    }
    sync();
    reduced.addEventListener("change", sync);
    return () => {
      cancelled = true;
      reduced.removeEventListener("change", sync);
    };
  }, []);

  return (
    <div className="home-backdrop" aria-hidden="true">
      {Shards && !failed ? (
        <Shards
          lightMode
          backgroundColor="transparent"
          shardColor="#33405c"
          accentColor="#4d82ff"
          material="glass"
          count={900}
          glow={0}
          grain={0.04}
          vignette={0.12}
          markers="plus"
          mouseInteraction
          pulseOnClick={false}
          holdToGather={false}
          intro={false}
          dpr={1.5}
          onError={() => setFailed(true)}
        />
      ) : (
        <GlassFallback />
      )}
    </div>
  );
}
