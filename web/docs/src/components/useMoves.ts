/** Moves pages in the tree. They show in their new place at once, and go back when refused. */
import { useRef, useState } from 'react';
import { api, ApiError } from '@polder/ui';
import { pageMoved, pagePath, type TreeNode } from '../data';
import { applyMove, type Place } from './drop';

interface Pending extends Place {
  number: number;
  id: string;
}

export function useMoves(items: TreeNode[] | undefined, reload: () => Promise<void>) {
  const [pending, setPending] = useState<Pending[]>([]);
  const [refused, setRefused] = useState<string>();
  const queue = useRef(Promise.resolve());
  const last = useRef(0);

  function move(node: TreeNode, place: Place) {
    const number = ++last.current;
    setRefused(undefined);
    setPending((old) => [...old, { ...place, number, id: node.id }]);
    // One at a time, so that they arrive in the order they were made.
    queue.current = queue.current.then(async () => {
      try {
        // Only the place changes, so whatever else was changed in the page is fine.
        await api.patch(pagePath(node.id), place, { ifMatch: '*' });
        pageMoved(node.id);
      } catch (error) {
        const why = error instanceof ApiError ? `${error.title}. ${error.fix}` : 'Something went wrong. Try again.';
        setRefused(`“${node.title}” was not moved. ${why}`);
      }
      await reload();
      setPending((old) => old.filter((one) => one.number !== number));
    });
  }

  return {
    items: items && pending.reduce((tree, one) => applyMove(tree, one.id, one), items),
    move,
    refused,
    dismiss: () => setRefused(undefined),
  };
}
