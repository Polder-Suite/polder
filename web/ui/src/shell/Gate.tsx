/** What the screens before you are signed in have in common. */
import { useEffect, useState, type FormEvent, type ReactNode } from 'react';
import { ProductIcon, type Product } from '../components/ProductIcon';
import type { Session } from '../session';
import { ThemeSelect } from './ThemeSelect';

export function Gate({ product, title, children }: { product: Product; title: string; children: ReactNode }) {
  useEffect(() => {
    document.title = title;
  }, [title]);
  return (
    <div className="pl-gate">
      <main>
        <ProductIcon product={product} size={40} />
        <span className="pl-beta">Free beta</span>
        <h1 className="pl-title">{title}</h1>
        {children}
        <ThemeSelect />
      </main>
    </div>
  );
}

/** For a screen that signs someone in. */
export interface DoorProps {
  product: Product;
  /** Such as `Polder On-call`. */
  name: string;
  /** Why someone is here, when they did not expect it. */
  notice?: string;
  /** Who is signed in now, in this browser. */
  current?: Session;
  onDone: (session: Session) => void;
}

export function useSubmit(submit: () => Promise<void>) {
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<unknown>();
  async function run() {
    setBusy(true);
    setError(undefined);
    try {
      await submit();
    } catch (caught) {
      setError(caught);
      setBusy(false);
    }
  }
  async function onSubmit(event: FormEvent) {
    event.preventDefault();
    await run();
  }
  return { busy, error, onSubmit, run };
}
