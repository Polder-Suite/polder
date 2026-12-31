import { StrictMode } from 'react';
import { createRoot } from 'react-dom/client';
import './tokens.css';
import './components.css';
import { PolderApp, type AppProps } from './shell/PolderApp';
import { applyTheme } from './theme';

export function startApp(props: AppProps) {
  applyTheme();
  createRoot(document.getElementById('root')!).render(
    <StrictMode>
      <PolderApp {...props} />
    </StrictMode>,
  );
}
