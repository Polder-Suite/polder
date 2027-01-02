/** The list of things on most screens: a panel with a row for each. */
import type { ReactNode } from 'react';
import { Link } from '../router';
import { Icon } from './Icon';
import { RowMenu, type RowMenuProps } from './RowMenu';

export interface RowsProps {
  /** Leave out when a heading above the list says it. */
  label?: string;
  /** When the order means something. */
  ordered?: boolean;
  /** Only `Row`, or components that are one. */
  children: ReactNode;
}

export function Rows({ label, ordered, children }: RowsProps) {
  const List = ordered ? 'ol' : 'ul';
  return (
    <List className="pl-rows" aria-label={label}>
      {children}
    </List>
  );
}

export interface RowProps {
  title: ReactNode;
  /** Where the whole row goes. */
  href?: string;
  /** Instead of `href`, when opening it does more than going to an address. */
  onOpen?: () => void;
  /** The row of what is on the screen now. */
  current?: boolean;
  /** Before the title, such as an avatar or a checkbox. */
  lead?: ReactNode;
  /** One muted line under the title. */
  about?: ReactNode;
  /** More text under that. */
  children?: ReactNode;
  /** At the end: tags, a few words and at most one or two buttons. */
  side?: ReactNode;
  /** The other actions. Without any, there is no button for them. */
  menu?: RowMenuProps;
}

export function Row({ title, href, onOpen, current, lead, about, children, side, menu }: RowProps) {
  const opens = href !== undefined || onOpen !== undefined;
  return (
    <li className={`pl-rows__row${opens ? ' pl-rows__row--opens' : ''}${current ? ' pl-rows__row--current' : ''}`}>
      {lead && <div className="pl-rows__lead">{lead}</div>}
      <div className="pl-rows__body">
        <div className="pl-rows__main">
          <div className="pl-rows__title">
            {href !== undefined ? (
              <Link className="pl-rows__open" href={href} aria-current={current ? 'true' : undefined}>
                {title}
              </Link>
            ) : onOpen ? (
              <button type="button" className="pl-rows__open" onClick={onOpen}>
                {title}
              </button>
            ) : (
              title
            )}
          </div>
          {about && <div className="pl-rows__about">{about}</div>}
          {children}
        </div>
        {side && <div className="pl-rows__side">{side}</div>}
      </div>
      {menu && menu.actions.length > 0 && <RowMenu {...menu} />}
      {opens && (
        <span className="pl-rows__chevron">
          <Icon name="chevron" size={18} />
        </span>
      )}
    </li>
  );
}
