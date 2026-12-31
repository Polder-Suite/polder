import { useEffect } from 'react';
import { navigate, useSearch } from '@polder/ui';
import { pageAfter } from '../signUp';

/** `/sign-up` for someone who is signed in, also just after signing up. */
export function LeaveSignUp() {
  const next = pageAfter(useSearch());
  useEffect(() => navigate(next, { replace: true }), [next]);
  return null;
}
