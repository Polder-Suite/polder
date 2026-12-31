import { startApp } from '@polder/ui';
import './app.css';
import { OnCallMenu } from './Menu';
import { nav, routes, settings } from './routes';

startApp({ product: 'oncall', productName: 'On-call', nav, menu: OnCallMenu, settings, routes });
