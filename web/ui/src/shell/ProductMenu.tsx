/** The name of the product in the top bar, and the way to the other products. */
import { useCallback, useEffect, useId, useRef, useState, type KeyboardEvent } from 'react';
import { Icon } from '../components/Icon';
import { ProductIcon, type Product } from '../components/ProductIcon';
import type { InstalledProduct } from '../products';
import { Link } from '../router';
import { useSession } from '../session';
import { useWorkspaces } from '../workspaces';
import { useDismiss } from './useDismiss';

/** These do not exist yet. One that gets an address is a normal link instead. */
const UPCOMING: { key: string; icon: Product; name: string; description: string }[] = [
  { key: 'docs', icon: 'docs', name: 'Docs', description: 'Pages and runbooks' },
  { key: 'chat', icon: 'chat', name: 'Chat', description: 'Team rooms, and a room for every incident' },
];
const ICONS: Record<string, Product> = { 'on-call': 'oncall', catalog: 'catalog', work: 'work', docs: 'docs', chat: 'chat', hub: 'hub' };

export function ProductMenu({ product, productName }: { product: Product; productName: string }) {
  const { products } = useSession();
  const { carry } = useWorkspaces();
  const [open, setOpen] = useState(false);
  const id = useId();
  const menu = useRef<HTMLDivElement>(null);
  const button = useRef<HTMLButtonElement>(null);
  const close = useCallback(() => setOpen(false), []);
  useDismiss(open, close, menu, button);

  const upcoming = UPCOMING.filter(({ key }) => !products.some((product) => product.key === key));

  // Only the links, so the arrows skip what comes later.
  const items = () => [...(menu.current?.querySelectorAll<HTMLElement>('a[role="menuitem"]') ?? [])];
  useEffect(() => {
    if (open) items()[0]?.focus();
  }, [open]);

  function onKeyDown(event: KeyboardEvent) {
    const all = items();
    const now = all.indexOf(document.activeElement as HTMLElement);
    const next = { ArrowDown: now + 1, ArrowUp: now - 1, Home: 0, End: -1 }[event.key];
    if (next !== undefined) all.at(next % all.length)?.focus();
    // Enter follows a link by itself, but a menu also listens to the space bar.
    else if (event.key === ' ') all[now]?.click();
    else return;
    event.preventDefault();
  }

  const item = ({ key, name, description, url }: InstalledProduct) => (
  <Link
    key={key}
    role="menuitem"
    tabIndex={-1}
    href={url === null ? '/' : carry(url)}
    aria-current={url === null ? 'true' : undefined}
    aria-labelledby={`${id}-${key}`}
    aria-describedby={`${id}-${key}-about`}
    onClick={() => {
      // The focus must have a place to come back to.
      button.current?.focus();
      close();
    }}
  >
    <span aria-hidden="true">
      <ProductIcon product={ICONS[key]} size={28} />
    </span>
    <div>
      <strong id={`${id}-${key}`}>{name}</strong>
      <small id={`${id}-${key}-about`}>{description}</small>
    </div>
    {url === null && <Icon name="check" size={18} />}
  </Link>
  );

  const hub = products.find(({ key }) => key === 'hub');

  return (
    <div className="pl-top__name">
      <div className="pl-menu" ref={menu}>
        <button
          ref={button}
          type="button"
          className="pl-menu__button pl-menu__button--product"
          aria-haspopup="menu"
          aria-expanded={open}
          aria-controls={open ? id : undefined}
          onClick={() => setOpen(!open)}
          onKeyDown={(event) => {
            if (event.key !== 'ArrowDown') return;
            event.preventDefault();
            setOpen(true);
          }}
        >
          <span aria-hidden="true">
            <ProductIcon product={product} size={24} />
          </span>
          {productName}
          <span className="pl-hidden">, switch product</span>
          <Icon name="chevron" size={16} />
        </button>
        {open && (
          <div
            id={id}
            role="menu"
            aria-label="Products"
            // The focus never gets there, so a screen reader reads it when the menu opens.
            aria-describedby={upcoming.length > 0 ? `${id}-later` : undefined}
            className="pl-menu__panel pl-menu__panel--products"
            onKeyDown={onKeyDown}
          >
            {products.filter(({ key }) => key !== 'hub').map(item)}
            {upcoming.length > 0 && (
              <div id={`${id}-later`} role="group" aria-labelledby={`${id}-later-title`} className="pl-menu__later">
                <small id={`${id}-later-title`}>
                  Coming later
                </small>
                {upcoming.map(({ key, icon, name, description }) => (
                  <div
                    key={key}
                    role="menuitem"
                    aria-disabled="true"
                    aria-labelledby={`${id}-${key}`}
                    aria-describedby={`${id}-${key}-about`}
                  >
                    <span aria-hidden="true">
                      <ProductIcon product={icon} size={28} />
                    </span>
                    <div>
                      <strong id={`${id}-${key}`}>{name}</strong>
                      <small id={`${id}-${key}-about`}>{description}</small>
                    </div>
                  </div>
                ))}
              </div>
            )}
            {hub && (
              <>
                {/* Not a product: where you sign in to all of them. */}
                <div role="separator" className="pl-menu__line" />
                {item(hub)}
              </>
            )}
          </div>
        )}
      </div>
    </div>
  );
}
