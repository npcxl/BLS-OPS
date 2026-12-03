"use client";

import { forwardRef, useImperativeHandle } from "react";
import { motion, useAnimate, useReducedMotion } from "motion/react";
import type { AnimatedIconHandle, AnimatedIconProps } from "./types";

const BrandChromeIcon = forwardRef<AnimatedIconHandle, AnimatedIconProps>(
  ({ size = 24, color = "currentColor", strokeWidth = 2, className }, ref) => {
    const [scope, animate] = useAnimate();
    const reducedMotion = useReducedMotion();

    const start = () => {
      if (!scope.current || reducedMotion) return;
      void animate(".chrome-center", { scale: [1, 1.15, 1] }, { duration: 0.3 });
      void animate(
        ".chrome-rotator",
        { rotate: 90 },
        { duration: 0.5, ease: [0.34, 1.56, 0.64, 1] },
      );
    };

    const stop = () => {
      if (!scope.current || reducedMotion) return;
      void animate(".chrome-rotator", { rotate: 0 }, { duration: 0.3 });
      void animate(".chrome-center", { scale: 1 }, { duration: 0.2 });
    };

    useImperativeHandle(ref, () => ({ startAnimation: start, stopAnimation: stop }));

    return (
      <motion.svg
        aria-hidden="true"
        ref={scope}
        className={className}
        width={size}
        height={size}
        viewBox="0 0 24 24"
        fill="none"
        stroke={color}
        strokeWidth={strokeWidth}
        strokeLinecap="round"
        strokeLinejoin="round"
        xmlns="http://www.w3.org/2000/svg"
        onHoverStart={start}
        onHoverEnd={stop}
      >
        <motion.g className="chrome-rotator" style={{ transformOrigin: "center" }}>
          <path d="M3 12a9 9 0 1 0 18 0a9 9 0 1 0 -18 0" />
          <path d="M12 9h8.4" />
          <path d="M14.598 13.5l-4.2 7.275" />
          <path d="M9.402 13.5l-4.2 -7.275" />
          <motion.path
            className="chrome-center"
            d="M9 12a3 3 0 1 0 6 0a3 3 0 1 0 -6 0"
            style={{ transformOrigin: "center" }}
          />
        </motion.g>
      </motion.svg>
    );
  },
);

BrandChromeIcon.displayName = "BrandChromeIcon";
export default BrandChromeIcon;
