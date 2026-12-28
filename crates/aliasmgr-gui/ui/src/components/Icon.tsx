import type { ReactNode, SVGProps } from "react";

export type IconName =
  | "plus"
  | "x"
  | "chevron-up"
  | "chevron-down"
  | "chevron-right"
  | "chevron-left"
  | "terminal"
  | "upload"
  | "download"
  | "search"
  | "edit"
  | "trash"
  | "copy"
  | "check"
  | "alert-triangle"
  | "alert-circle"
  | "info"
  | "circle-check"
  | "circle-x"
  | "circle"
  | "dots"
  | "dots-vertical"
  | "refresh"
  | "rotate"
  | "play"
  | "stethoscope"
  | "settings"
  | "list"
  | "folder"
  | "database"
  | "file-text"
  | "shield"
  | "arrow-left"
  | "power"
  | "globe"
  | "tag"
  | "clock"
  | "sliders"
  | "eye"
  | "archive"
  | "save"
  | "external-link"
  | "help"
  | "dashboard";

const ICON_PATHS: Record<IconName, ReactNode> = {
  plus: <path d="M8 3v10M3 8h10" />,
  x: <path d="M4 4l8 8M12 4l-8 8" />,
  "chevron-up": <path d="M4 10l4-4 4 4" />,
  "chevron-down": <path d="M4 6l4 4 4-4" />,
  "chevron-right": <path d="M6 4l4 4-4 4" />,
  "chevron-left": <path d="M10 4L6 8l4 4" />,
  terminal: (
    <>
      <rect x="2" y="3" width="12" height="10" rx="2" />
      <path d="M5 7l2 1.5L5 10M8.5 10H11" />
    </>
  ),
  upload: <path d="M8 11V3M5 6l3-3 3 3M3 12.5h10" />,
  download: <path d="M8 2.5v8M4.8 7.3L8 10.5l3.2-3.2M3 13h10" />,
  search: (
    <>
      <circle cx="7" cy="7" r="4.5" />
      <path d="M10.5 10.5L14 14" />
    </>
  ),
  edit: (
    <>
      <path d="M11.5 2.5l2 2-7.5 7.5-3 1 1-3z" />
      <path d="M9.5 4.5l2 2" />
    </>
  ),
  trash: <path d="M3 4.5h10M6.5 4.5V3h3v1.5M4.5 4.5l.5 8.5h6l.5-8.5M6.8 7v4M9.2 7v4" />,
  copy: (
    <>
      <rect x="5.5" y="5.5" width="8" height="8" rx="1.5" />
      <path d="M10.5 5.5V4A1.5 1.5 0 0 0 9 2.5H4A1.5 1.5 0 0 0 2.5 4v5A1.5 1.5 0 0 0 4 10.5h1.5" />
    </>
  ),
  check: <path d="M3 8.5l3.2 3.2L13 4.8" />,
  "alert-triangle": (
    <>
      <path d="M8 2.5l6 10.5H2z" />
      <path d="M8 6.5v3M8 11.4v.1" />
    </>
  ),
  "alert-circle": (
    <>
      <circle cx="8" cy="8" r="6" />
      <path d="M8 5v3.5M8 10.8v.1" />
    </>
  ),
  info: (
    <>
      <circle cx="8" cy="8" r="6" />
      <path d="M8 7.2v3.5M8 4.9v.1" />
    </>
  ),
  "circle-check": (
    <>
      <circle cx="8" cy="8" r="6" />
      <path d="M5.2 8.2l1.9 1.9 3.7-3.9" />
    </>
  ),
  "circle-x": (
    <>
      <circle cx="8" cy="8" r="6" />
      <path d="M5.8 5.8l4.4 4.4M10.2 5.8l-4.4 4.4" />
    </>
  ),
  circle: <circle cx="8" cy="8" r="5.5" />,
  dots: (
    <>
      <circle cx="3.5" cy="8" r="1" fill="currentColor" stroke="none" />
      <circle cx="8" cy="8" r="1" fill="currentColor" stroke="none" />
      <circle cx="12.5" cy="8" r="1" fill="currentColor" stroke="none" />
    </>
  ),
  "dots-vertical": (
    <>
      <circle cx="8" cy="3.5" r="1" fill="currentColor" stroke="none" />
      <circle cx="8" cy="8" r="1" fill="currentColor" stroke="none" />
      <circle cx="8" cy="12.5" r="1" fill="currentColor" stroke="none" />
    </>
  ),
  refresh: (
    <>
      <path d="M13 6.5A5.5 5.5 0 1 0 12.6 10" />
      <path d="M13 2.5v4h-4" />
    </>
  ),
  rotate: (
    <>
      <path d="M3 6.5A5.5 5.5 0 1 1 3.4 10" />
      <path d="M3 2.5v4h4" />
    </>
  ),
  play: <path d="M5 3.5l7 4.5-7 4.5z" />,
  stethoscope: (
    <>
      <path d="M4 2.5v4a3 3 0 0 0 6 0v-4M4 2.5h1.5M8.5 2.5H10M7 9.5v1.5a2.5 2.5 0 0 0 5 0V9" />
      <circle cx="12" cy="7.8" r="1.2" />
    </>
  ),
  settings: (
    <>
      <circle cx="8" cy="8" r="2" />
      <path d="M8 2v1.6M8 12.4V14M2 8h1.6M12.4 8H14M3.8 3.8l1.1 1.1M11.1 11.1l1.1 1.1M12.2 3.8l-1.1 1.1M4.9 11.1l-1.1 1.1" />
    </>
  ),
  list: <path d="M5.5 4h8M5.5 8h8M5.5 12h8M2.8 4h.2M2.8 8h.2M2.8 12h.2" />,
  folder: <path d="M2.5 4.5a1 1 0 0 1 1-1h3l1.3 1.5h4.7a1 1 0 0 1 1 1v6a1 1 0 0 1-1 1h-9a1 1 0 0 1-1-1z" />,
  database: (
    <>
      <ellipse cx="8" cy="4" rx="5" ry="2" />
      <path d="M3 4v4c0 1.1 2.2 2 5 2s5-.9 5-2V4M3 8v4c0 1.1 2.2 2 5 2s5-.9 5-2V8" />
    </>
  ),
  "file-text": (
    <>
      <path d="M4 2.5h5l3 3v8H4z" />
      <path d="M9 2.5v3h3M6 8h4M6 10.5h4" />
    </>
  ),
  shield: <path d="M8 2l5 2v3.5c0 3-2.1 5.4-5 6.5-2.9-1.1-5-3.5-5-6.5V4z" />,
  "arrow-left": <path d="M12.5 8h-9M7 3.5L2.5 8 7 12.5" />,
  power: <path d="M8 2.5v5M4.8 4.8a5 5 0 1 0 6.4 0" />,
  globe: (
    <>
      <circle cx="8" cy="8" r="6" />
      <path d="M2 8h12M8 2c1.8 1.7 2.7 3.7 2.7 6S9.8 12.3 8 14M8 2C6.2 3.7 5.3 5.7 5.3 8s.9 4.3 2.7 6" />
    </>
  ),
  tag: (
    <>
      <path d="M2.5 8.6V3h5.6l5.4 5.4-5 5z" />
      <circle cx="5.2" cy="5.2" r="0.8" />
    </>
  ),
  clock: (
    <>
      <circle cx="8" cy="8" r="6" />
      <path d="M8 4.8V8l2.3 1.5" />
    </>
  ),
  sliders: (
    <>
      <path d="M2.5 4.5h6M11 4.5h2.5M2.5 11.5h2.5M7 11.5h6.5" />
      <circle cx="9.8" cy="4.5" r="1.4" />
      <circle cx="5.8" cy="11.5" r="1.4" />
    </>
  ),
  eye: (
    <>
      <path d="M1.5 8S4 3.8 8 3.8 14.5 8 14.5 8 12 12.2 8 12.2 1.5 8 1.5 8z" />
      <circle cx="8" cy="8" r="2" />
    </>
  ),
  archive: (
    <>
      <rect x="2" y="3" width="12" height="3" rx="1" />
      <path d="M3 6v6a1 1 0 0 0 1 1h8a1 1 0 0 0 1-1V6M6.5 8.5h3" />
    </>
  ),
  save: <path d="M3 2.5h8l2.5 2.5v8.5H3zM5 2.5v3.5h5V2.5M5 13.5V9.5h6v4" />,
  "external-link": <path d="M9 3h4v4M13 3l-6 6M7 4H3.5v8.5H12V9" />,
  help: (
    <>
      <circle cx="8" cy="8" r="6" />
      <path d="M6.2 6.2a1.9 1.9 0 1 1 2.9 1.6c-.7.4-1.1.8-1.1 1.6M8 11.6v.1" />
    </>
  ),
  dashboard: (
    <>
      <rect x="2.5" y="2.5" width="4.5" height="4.5" rx="1" />
      <rect x="9" y="2.5" width="4.5" height="4.5" rx="1" />
      <rect x="2.5" y="9" width="4.5" height="4.5" rx="1" />
      <rect x="9" y="9" width="4.5" height="4.5" rx="1" />
    </>
  ),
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
