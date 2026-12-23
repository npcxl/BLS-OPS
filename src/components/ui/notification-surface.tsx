import { onMac } from "@/platform/macos/bridge";
import type { ComponentProps } from "react";
import { Notification } from "konsta/react";
import { cn } from "@/lib/cn";

/** Konsta notification layout, hosted by the caller at its existing position. */
export function NotificationSurface({ className, ...props }: ComponentProps<"div">) {
  if (onMac()) return <div className={className} {...props} />;
  return (
    <Notification
      {...{ ios: true }}
      opened
      colors={{ bgIos: "bg-surface-1/95" }}
      className={cn(
        "!relative !inset-auto !m-0 !w-full !max-w-full !rounded-3xl !p-4 !text-fg !touch-auto md:!start-auto md:!ms-0 md:!w-full",
        "border border-line/60 shadow-lg backdrop-blur-md",
        className,
      )}
      {...props}
    />
  );
}
