import { useEffect, useRef, useState } from 'react';
import { Button } from '../components/Button';
import { Avatar } from '../components/display';
import { Icon, type IconName } from '../components/Icon';
import type { Product } from '../components/ProductIcon';
import { EmptyState } from '../components/states';
import { SIGN_IN_SETTINGS_PATH } from '../hub';
import { Link, matchPath, usePath, type Route } from '../router';
import { useSession, type Session } from '../session';
import { SignInSettingsPage } from '../SignInSettingsPage';
import { TOKENS_PATH, TokensPage } from '../TokensPage';
import { PersonMenu } from './PersonMenu';
import { ProductMenu } from './ProductMenu';

export interface NavItem {
  label: string;
  icon: IconName;
  href: string;
  /** Other path starts that belong to this item. */
  also?: string[];
  /** Hides the page for people without it. */
  permission?: string;
}

export interface AccountPage extends Route {
  label: string;
  /** Hides it in the menu for people without it. */
  permission?: string;
  /** Hides it in the menu when this says no. */
  shown?: (session: Session) => boolean;
}

export interface LayoutProps {
  product: Product;
  /** Such as `On-call`. */
  productName: string;
  nav: NavItem[];
  routes: Route[];
  /** The pages in the menu of the person. */
  account?: AccountPage[];
}

/** Every product has these. Hub has its own. */
const PRODUCT_ACCOUNT: AccountPage[] = [
  { label: 'API tokens', path: TOKENS_PATH, render: () => <TokensPage /> },
  {
    label: 'Sign-in settings',
    path: SIGN_IN_SETTINGS_PATH,
    permission: 'accounts:write',
    render: () => <SignInSettingsPage />,
  },
];

function isCurrent(item: NavItem, path: string) {
  return [item.href, ...(item.also ?? [])].some(
    (start) => path === start || (start !== '/' && path.startsWith(`${start}/`)),
  );
}

export function Layout({ product, productName, nav, routes, account = PRODUCT_ACCOUNT }: LayoutProps) {
  const path = usePath();
  const session = useSession();
  const { workspace, can } = session;
  const [menuOpen, setMenuOpen] = useState(false);
  const main = useRef<HTMLElement>(null);
  const isShown = (item: { permission?: string }) => !item.permission || can(item.permission);
  const shown = useRef(path);

  useEffect(() => {
    setMenuOpen(false);
    // Tells a screen reader that there is a new page.
    if (shown.current !== path) main.current?.focus();
    shown.current = path;
  }, [path]);

  let page = <EmptyState title="This page does not exist">Check the address, or choose a page in the menu.</EmptyState>;
  for (const route of [...routes, ...account]) {
    const params = matchPath(route.path, path);
    if (params) {
      // A new path starts a new page, so that no state from the old one stays behind.
      page = <div className="pl-stack" key={path}>{route.render(params)}</div>;
      break;
    }
  }

  return (
    <div className="pl-app">
      <a className="pl-skip" href="#main">
        Skip to content
      </a>
      <header className="pl-top">
        <Button
          variant="quiet"
          icon="menu"
          label="Menu"
          className="pl-top__menu"
          aria-expanded={menuOpen}
          aria-controls="side-nav"
          onClick={() => setMenuOpen(!menuOpen)}
        />
        <ProductMenu product={product} productName={productName} />
        <PersonMenu pages={account.filter((item) => isShown(item) && (item.shown?.(session) ?? true))} />
      </header>
      <div className="pl-body">
        <nav
          id="side-nav"
          className={menuOpen ? 'pl-side pl-side--open' : 'pl-side'}
          aria-label={productName}
          onKeyDown={(event) => event.key === 'Escape' && setMenuOpen(false)}
        >
          <div className="pl-side__head">
            <Avatar name={workspace.name} kind="thing" size={32} decorative />
            <div>
              {workspace.name}
              <small>{productName}</small>
            </div>
          </div>
          {nav.filter(isShown).map((item) => (
            <Link
              key={item.href}
              href={item.href}
              aria-current={isCurrent(item, path) ? 'page' : undefined}
              onClick={() => setMenuOpen(false)}
            >
              <Icon name={item.icon} />
              {item.label}
            </Link>
          ))}
        </nav>
        <main className="pl-main" id="main" ref={main} tabIndex={-1}>
          {page}
        </main>
      </div>
    </div>
  );
}
