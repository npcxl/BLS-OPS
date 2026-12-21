import { Icon } from "@iconify/react";
import type { AnimatedIconProps } from "@/components/its-hover";
import { FILE_ICONS } from "@/lib/icons/vscode-file-icons";

export function GitLogoIcon({ size = 16, className }: AnimatedIconProps) {
  return <Icon icon={FILE_ICONS.git} width={size} height={size} className={className} aria-hidden="true" />;
}
