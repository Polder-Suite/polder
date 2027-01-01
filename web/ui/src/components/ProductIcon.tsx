import { useId } from 'react';

export type Product = 'polder' | 'hub' | 'catalog' | 'oncall' | 'work' | 'docs' | 'chat';

const BY_KEY: Record<string, Product> = { 'on-call': 'oncall', catalog: 'catalog', work: 'work', docs: 'docs', chat: 'chat', hub: 'hub' };

/** The icon of a product by its key, such as `on-call`. The Polder mark for one that has none. */
export function productIcon(key: string): Product {
  return BY_KEY[key] ?? 'polder';
}

export interface ProductIconProps {
  product?: Product;
  size?: number;
  label?: string;
}

const FOLD_BIG = 'M88 0H176A88 88 0 0 1 176 176H88Z';
const FOLD_LEAF = 'M0 224V176A88 88 0 0 1 88 88H176V176H88A104.7 104.7 0 0 1 0 224Z';
const FOLD_OVERLAP = 'M88 88H176V176H88Z';
const GLYPHS = {
  catalog: 'M146 58H158V70H146ZM194 58H206V70H194ZM146 106H158V118H146ZM194 106H206V118H194Z',
  work: 'M140 90L166 116L214 62',
  oncall: 'M176 50V90L204 106',
  docs: 'M144 56H208M144 88H208M144 120H182',
  chat: 'M138 52H214V108H178L154 130V108H138Z',
};
const NAMES = { catalog: 'Catalog', oncall: 'On-call', work: 'Work', docs: 'Docs', chat: 'Chat' };

export function ProductIcon({ product = 'polder', size = 32, label }: ProductIconProps) {
  const gradient = `pl-fold-${useId().replace(/:/g, '')}`;
  const shared = { width: (size * 264) / 224, height: size, viewBox: '0 0 264 224', role: 'img' };
  if (product === 'polder' || product === 'hub') {
    return (
      <svg className="pl-icon" {...shared} aria-label={label ?? (product === 'hub' ? 'Polder Hub' : 'Polder')}>
        <path d={FOLD_BIG} className="pl-product__fold-blue" />
        <path d={FOLD_LEAF} className="pl-product__fold-violet" />
        <path d={FOLD_OVERLAP} className="pl-product__fold-overlap" />
      </svg>
    );
  }
  return (
    <svg
      className={`pl-icon pl-product--${product}`}
      {...shared}
      aria-label={label ?? `Polder ${NAMES[product]}`}
    >
      <linearGradient id={gradient} gradientUnits="userSpaceOnUse" x1="88" y1="160" x2="150" y2="118">
        <stop className="pl-product__stop" />
        <stop offset="1" className="pl-product__stop" stopOpacity="0" />
      </linearGradient>
      <path d={FOLD_LEAF} className="pl-product__leaf" />
      <path d={FOLD_BIG} className="pl-product__body" />
      <path d={FOLD_OVERLAP} fill={`url(#${gradient})`} />
      <path
        d={GLYPHS[product]}
        fill="none"
        stroke="#fff"
        strokeWidth="15"
        strokeLinecap="round"
        strokeLinejoin="round"
      />
    </svg>
  );
}
