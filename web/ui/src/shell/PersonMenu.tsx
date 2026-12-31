import { useCallback, useRef, useState } from 'react';
import { Button, LinkButton } from '../components/Button';
import { Avatar } from '../components/display';
import type { Product } from '../components/ProductIcon';
import { ErrorState } from '../components/states';
import { SIGN_IN_SETTINGS_PATH } from '../hub';
import { useSession } from '../session';
import { TOKENS_PATH } from '../TokensPage';
import { PasswordDialog } from './PasswordDialog';
import { ThemeSelect } from './ThemeSelect';
import { useDismiss } from './useDismiss';

export function PersonMenu({ product }: { product: Product }) {
  const { person, can, signOut, sign_in: signIn } = useSession();
  const [open, setOpen] = useState(false);
  const [changing, setChanging] = useState(false);
  const [error, setError] = useState<unknown>();
  const menu = useRef<HTMLDivElement>(null);
  const button = useRef<HTMLButtonElement>(null);

  const close = useCallback(() => setOpen(false), []);
  useDismiss(open, close, menu, button);

  return (
    <div className="pl-menu" ref={menu}>
      <button
        ref={button}
        type="button"
        className="pl-menu__button"
        aria-expanded={open}
        aria-label={`Your account, ${person.name}`}
        onClick={() => setOpen(!open)}
      >
        <Avatar name={person.name} size={32} decorative />
      </button>
      {open && (
        <div className="pl-menu__panel">
          <div>
            <strong>{person.name}</strong>
            <div className="pl-key">{person.key}</div>
          </div>
          <ThemeSelect />
          {error !== undefined && <ErrorState error={error} />}
          {signIn.with && (
            <LinkButton variant="secondary" href={signIn.with.address}>
              Manage your account
            </LinkButton>
          )}
          {product !== 'hub' && (
            <LinkButton variant="secondary" href={TOKENS_PATH} onClick={() => setOpen(false)}>
              API tokens
            </LinkButton>
          )}
          {product !== 'hub' && can('accounts:write') && (
            <LinkButton variant="secondary" href={SIGN_IN_SETTINGS_PATH} onClick={() => setOpen(false)}>
              Sign-in settings
            </LinkButton>
          )}
          {signIn.password !== 'not_used' && (
            <Button
              variant="secondary"
              onClick={() => {
                // The menu closes, so the focus must have a place to come back to.
                button.current?.focus();
                setOpen(false);
                setChanging(true);
              }}
            >
              {signIn.password === 'set' ? 'Change password' : 'Choose a password'}
            </Button>
          )}
          <Button variant="secondary" onClick={() => signOut().catch(setError)}>
            Sign out
          </Button>
        </div>
      )}
      <PasswordDialog open={changing} onClose={() => setChanging(false)} />
    </div>
  );
}
