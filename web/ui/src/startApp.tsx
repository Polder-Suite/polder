import { StrictMode } from 'react';
import { createRoot } from 'react-dom/client';
import './tokens.css';
import './components.css';
import type { LayoutProps } from './shell/Layout';
import { PolderApp } from './shell/PolderApp';
import { applyTheme } from './theme';

export function startApp(props: LayoutProps) {
  applyTheme();
  createRoot(document.getElementById('root')!).render(
    <StrictMode>
      <PolderApp {...props} />
    </StrictMode>,
  );
}
