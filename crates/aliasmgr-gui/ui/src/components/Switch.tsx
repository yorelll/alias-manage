import type { ButtonHTMLAttributes } from "react";

interface SwitchProps extends Omit<ButtonHTMLAttributes<HTMLButtonElement>, "onChange" | "role" | "aria-checked" | "type"> {
  checked: boolean;
  /** Accessible name: include the item this switch controls. */
  label: string;
  busy?: boolean;
  onChange: (checked: boolean) => void;
  size?: "sm" | "md";
}

/**
 * Accessible switch. Uses a real button with role="switch" so it is reachable
 * by keyboard and announced with its checked state; busy disables it and marks
 * aria-busy while the backend call runs.
 */
export function Switch({
  checked,
  label,
  busy = false,
  disabled = false,
  onChange,
  onClick,
  className,
  size = "md",
  ...rest
}: SwitchProps) {
  return (
    <button
      type="button"
      role="switch"
      aria-checked={checked}
      aria-label={label}
      aria-busy={busy || undefined}
      className={`switch switch-${size}${checked ? " is-on" : ""}${busy ? " is-busy" : ""}${className ? ` ${className}` : ""}`}
      disabled={disabled || busy}
      onClick={(event) => {
        onClick?.(event);
        if (!event.defaultPrevented && !(disabled || busy)) onChange(!checked);
      }}
      {...rest}
    >
      <span className="switch-thumb" aria-hidden="true" />
    </button>
  );
}

export default Switch;
