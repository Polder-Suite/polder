import { startApp } from '@polder/ui';
import './app.css';
import { HeaderSearch } from './Frame';
import { DocsMenu } from './Menu';
import { nav, routes, settings } from './routes';

startApp({ product: 'docs', productName: 'Docs', nav, header: HeaderSearch, menu: DocsMenu, settings, routes });
