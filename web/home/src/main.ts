import { startGlide } from './glide';
import './home.css';
import { startBar, startLinks } from './navigation';
import { showGitHubLinks, showHubLinks, showRailwayLink } from './page';

/** Every GitHub link on the page. */
const GITHUB = 'https://github.com/Polder-Suite/polder';

/** The template from `docs/railway-template.md`. */
const RAILWAY = 'https://railway.com/deploy/polder-suite';

showGitHubLinks(GITHUB);
showRailwayLink(RAILWAY);
// Set when the page is built, see `.github/workflows/homepage.yml`.
showHubLinks(import.meta.env.VITE_HUB_URL ?? '');
startBar();
startLinks();
startGlide();
