import { startApp } from '@polder/ui';
import './app.css';
import { WorkMenu } from './Menu';
import { nav, routes, settings } from './routes';

startApp({ product: 'work', productName: 'Work', nav, menu: WorkMenu, settings, routes });
