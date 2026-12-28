import { useEffect, useRef, useState } from "react";
import type { KeyboardEvent, ReactNode } from "react";
import type { IconName } from "./Icon";
import { Icon } from "./Icon";
import { isImeComposing } from "../lib";

export interface MenuItem {
  id: string;
  label: string;
  icon?: IconName;
  danger?: boolean;
  disabled?: boolean;
  title?: string;
  onSelect: () => void;
}

interface MenuProps {
  /** Accessible name of the trigger and menu, e.g. "Actions for backup-db". */
  label: string;
  items: MenuItem[];
  triggerContent?: ReactNode;
  triggerClassName?: string;
  align?: "start" | "end";
  testId?: string;
  disabled?: boolean;
  busy?: boolean;
  describedBy?: string;
  title?: string;
}

/**
 * Accessible action menu following the WAI-ARIA menu button pattern:
 * aria-haspopup/expanded on the trigger, role=menu/menuitem, Arrow/Home/End
 * navigation, Escape/click-outside closes and returns focus to the trigger.
 */
export function Menu({
  label,
  items,
  triggerContent,
  triggerClassName,
  align = "end",
  testId,
  disabled = false,
  busy = false,
  describedBy,
  title,
}: MenuProps) {
  const [open, setOpen] = useState(false);
  const rootRef = useRef<HTMLDivElement | null>(null);
  const triggerRef = useRef<HTMLButtonElement | null>(null);
  const menuRef = useRef<HTMLDivElement | null>(null);
  const itemRefs = useRef<Array<HTMLButtonElement | null>>([]);

  const close = (restoreFocus: boolean) => {
    setOpen(false);
    if (restoreFocus) triggerRef.current?.focus();
  };

  useEffect(() => {
    if (!open) return;
    const firstEnabled = items.findIndex((item) => !item.disabled);
    // With every item disabled there is no focusable menuitem: put focus on the
    // menu container so Escape/Tab and arrow keys still work there.
    if (firstEnabled >= 0) itemRefs.current[firstEnabled]?.focus();
    else menuRef.current?.focus();
    const onPointerDown = (event: PointerEvent) => {
      if (!rootRef.current?.contains(event.target as Node)) setOpen(false);
    };
    document.addEventListener("pointerdown", onPointerDown);
    return () => { document.removeEventListener("pointerdown", onPointerDown); };
  }, [open, items]);

  const focusItem = (index: number) => {
    const enabled = items.map((item, position) => (item.disabled ? -1 : position)).filter((position) => position >= 0);
    if (enabled.length === 0) return;
    const wrapped = ((index % enabled.length) + enabled.length) % enabled.length;
    itemRefs.current[enabled[wrapped]]?.focus();
  };

  const onTriggerKeyDown = (event: KeyboardEvent<HTMLButtonElement>) => {
    if (isImeComposing(event)) return;
    if (open && event.key === "Escape") {
      event.preventDefault();
      close(true);
      return;
    }
    if (!open && (event.key === "ArrowDown" || event.key === "ArrowUp")) {
      event.preventDefault();
      setOpen(true);
    }
  };

  const onMenuKeyDown = (event: KeyboardEvent<HTMLDivElement>) => {
    if (isImeComposing(event)) return;
    const current = itemRefs.current.findIndex((node) => node === document.activeElement);
    if (event.key === "Escape") {
      event.preventDefault();
      close(true);
    } else if (event.key === "Tab") {
      // Put focus back on the trigger before the browser advances Tab, so the
      // next stop is the control after the trigger instead of the page body.
      close(true);
    } else if (event.key === "ArrowDown") {
      event.preventDefault();
      focusItem(current + 1);
    } else if (event.key === "ArrowUp") {
      event.preventDefault();
      focusItem(current - 1);
    } else if (event.key === "Home") {
      event.preventDefault();
      focusItem(0);
    } else if (event.key === "End") {
      event.preventDefault();
      focusItem(items.length - 1);
    }
  };

  return (
    <div className="menu-root" ref={rootRef} data-testid={testId}>
      <button
        ref={triggerRef}
        type="button"
        className={`icon-button menu-trigger${triggerClassName ? ` ${triggerClassName}` : ""}`}
        aria-haspopup="menu"
        aria-expanded={open}
        aria-label={label}
        aria-describedby={describedBy}
        title={title}
        disabled={disabled || busy}
        aria-busy={busy || undefined}
        onClick={() => setOpen((value) => !value)}
        onKeyDown={onTriggerKeyDown}
      >
        {triggerContent ?? <Icon name="dots" size={16} />}
      </button>
      {open && (
        <div
          ref={menuRef}
          className={`menu-popover menu-align-${align}`}
          role="menu"
          aria-label={label}
          tabIndex={-1}
          onKeyDown={onMenuKeyDown}
        >
          {items.map((item, index) => (
            <button
              key={item.id}
              ref={(node) => { itemRefs.current[index] = node; }}
              type="button"
              role="menuitem"
              tabIndex={-1}
              className={`menu-item${item.danger ? " menu-item-danger" : ""}`}
              disabled={item.disabled}
              title={item.title}
              onClick={() => {
                close(true);
                item.onSelect();
              }}
            >
              {item.icon && <Icon name={item.icon} size={14} />}
              <span>{item.label}</span>
            </button>
          ))}
        </div>
      )}
    </div>
  );
}

export default Menu;
