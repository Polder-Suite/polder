import { useEffect, useRef, useState } from 'react';
import { Button } from '../components/Button';
import { Avatar } from '../components/display';
import { Icon, type IconName } from '../components/Icon';
import type { Product } from '../components/ProductIcon';
import { EmptyState } from '../components/states';
import { SIGN_IN_SETTINGS_PATH } from '../hub';
import { Link, matchPath, usePath, type Route } from '../router';
import { useSession } from '../session';
import { SignInSettingsPage } from '../SignInSettingsPage';
import { TOKENS_PATH, TokensPage } from '../TokensPage';
import { LinkNotice } from './LinkNotice';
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

export interface LayoutProps {
  product: Product;
  /** Such as `On-call`. */
  productName: string;
  nav: NavItem[];
  routes: Route[];
  /** Pages for someone who is signed in, without the menus around them. */
  gates?: Route[];
}

/** Pages that every product has, reached through the menu of the person. */
const SHARED_ROUTES: Route[] = [
  { path: TOKENS_PATH, render: () => <TokensPage /> },
  { path: SIGN_IN_SETTINGS_PATH, render: () => <SignInSettingsPage /> },
];

function isCurrent(item: NavItem, path: string) {
  return [item.href, ...(item.also ?? [])].some(
    (start) => path === start || (start !== '/' && path.startsWith(`${start}/`)),
  );
}

export function Layout({ product, productName, nav, routes }: LayoutProps) {
  const path = usePath();
  const { workspace, can } = useSession();
  const [menuOpen, setMenuOpen] = useState(false);
  const main = useRef<HTMLElement>(null);
  const shown = useRef(path);

  useEffect(() => {
    setMenuOpen(false);
    // Tells a screen reader that there is a new page.
    if (shown.current !== path) main.current?.focus();
    shown.current = path;
  }, [path]);

  let page = <EmptyState title="This page does not exist">Check the address, or choose a page in the menu.</EmptyState>;
  for (const route of [...routes, ...(product === 'hub' ? [] : SHARED_ROUTES)]) {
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
        <PersonMenu product={product} />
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
          {nav.filter((item) => !item.permission || can(item.permission)).map((item) => (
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
          <LinkNotice />
          {page}
        </main>
      </div>
    </div>
  );
}
