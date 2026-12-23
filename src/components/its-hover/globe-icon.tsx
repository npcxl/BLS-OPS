import { forwardRef, useImperativeHandle, useState } from "react";
import { motion, useReducedMotion } from "motion/react";
import type { AnimatedIconHandle, AnimatedIconProps } from "./types";

// Keep the shared Globe export for existing web, gateway and URL actions.
const GlobeIcon = forwardRef<AnimatedIconHandle, AnimatedIconProps>(
  ({ size = 24, color = "currentColor", strokeWidth = 1.8, className }, ref) => {
    const [active, setActive] = useState(false);
    const reducedMotion = useReducedMotion();
    useImperativeHandle(ref, () => ({
      startAnimation: () => setActive(true),
      stopAnimation: () => setActive(false),
    }), []);

    return (
      <motion.svg
        className={className}
        onHoverStart={() => setActive(true)}
        onHoverEnd={() => setActive(false)}
        width={size}
        height={size}
        viewBox="0 0 24 24"
        fill="none"
        stroke={color}
        strokeWidth={strokeWidth}
        strokeLinecap="round"
        strokeLinejoin="round"
        aria-hidden="true"
      >
        <rect x="2" y="3.5" width="20" height="17" rx="3" />
        <path d="M2 8.5h20" />
        <motion.path
          d="M6.5 15h7"
          initial={false}
          animate={{ pathLength: active && !reducedMotion ? 1 : 0.6 }}
          transition={{ duration: 0.22, ease: "easeOut" }}
        />
      </motion.svg>
    );
  },
);

GlobeIcon.displayName = "GlobeIcon";
export default GlobeIcon;
