import { forwardRef, type ButtonHTMLAttributes, type ReactNode } from 'react';
import { Link, type LinkProps } from '../router';
import { Icon, type IconName } from './Icon';

export type ButtonVariant = 'primary' | 'secondary' | 'quiet' | 'danger';
export type ButtonSize = 'default' | 'large' | 'xlarge';

interface Look {
  variant?: ButtonVariant;
  size?: ButtonSize;
  icon?: IconName;
}

export interface ButtonProps extends ButtonHTMLAttributes<HTMLButtonElement>, Look {
  /** The name of a button that only shows an icon. */
  label?: string;
  /** Disables the button while its action runs. */
  busy?: boolean;
}

function classes({ variant = 'primary', size = 'default' }: Look, only: boolean, extra?: string) {
  return [
    'pl-btn',
    `pl-btn--${variant}`,
    size !== 'default' && `pl-btn--${size}`,
    only && 'pl-btn--icon',
    extra,
  ]
    .filter(Boolean)
    .join(' ');
}

export const Button = forwardRef<HTMLButtonElement, ButtonProps>(function Button(
  { variant, size, icon, label, busy, disabled, className, children, type = 'button', ...rest },
  ref,
) {
  const only = Boolean(icon) && !children;
  return (
    <button
      ref={ref}
      type={type}
      disabled={disabled || busy}
      aria-busy={busy || undefined}
      aria-label={only ? label : undefined}
      className={classes({ variant, size }, only, className)}
      {...rest}
    >
      {icon && <Icon name={icon} size={18} />}
      {children}
    </button>
  );
});

/** A link to another screen that looks like a button. */
export function LinkButton({
  variant,
  size,
  icon,
  className,
  children,
  ...rest
}: LinkProps & Look & { children: ReactNode }) {
  return (
    <Link className={classes({ variant, size }, false, className)} {...rest}>
      {icon && <Icon name={icon} size={18} />}
      {children}
    </Link>
  );
}
