import type { ReactNode, SVGProps } from "react";

export type IconName =
  | "plus"
  | "x"
  | "chevron-up"
  | "chevron-down"
  | "chevron-right"
  | "terminal"
  | "upload";

const ICON_PATHS: Record<IconName, ReactNode> = {
  plus: <path d="M8 3v10M3 8h10" />,
  x: <path d="M4 4l8 8M12 4l-8 8" />,
  "chevron-up": <path d="M4 10l4-4 4 4" />,
  "chevron-down": <path d="M4 6l4 4 4-4" />,
  "chevron-right": <path d="M6 4l4 4-4 4" />,
  terminal: (
    <>
      <rect x="2" y="3" width="12" height="10" rx="2" />
      <path d="M5 7l2 1.5L5 10M8.5 10H11" />
    </>
  ),
  upload: <path d="M8 11V3M5 6l3-3 3 3M3 12.5h10" />,
};

interface IconProps extends Omit<SVGProps<SVGSVGElement>, "name" | "width" | "height"> {
  name: IconName;
  size?: number;
}

/** Small inline line icon, decorative by default: adjacent text names the control. */
export function Icon({ name, size = 16, className, ...rest }: IconProps) {
  return (
    <svg
      className={className ? `icon ${className}` : "icon"}
      width={size}
      height={size}
      viewBox="0 0 16 16"
      fill="none"
      stroke="currentColor"
      strokeWidth="1.5"
      strokeLinecap="round"
      strokeLinejoin="round"
      aria-hidden="true"
      focusable="false"
      {...rest}
    >
      {ICON_PATHS[name]}
    </svg>
  );
}

export default Icon;
