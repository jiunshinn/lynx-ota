import { pluginReactLynx } from '@lynx-js/react-rsbuild-plugin';
import { defineConfig } from '@lynx-js/rspeedy';

export default defineConfig({
  source: {
    define: {
      OTA_LABEL: JSON.stringify(process.env.OTA_LABEL ?? 'Embedded'),
      OTA_COLOR: JSON.stringify(process.env.OTA_COLOR ?? '#555555'),
      OTA_MODE: JSON.stringify(process.env.OTA_MODE ?? 'ok'),
    },
  },
  plugins: [pluginReactLynx()],
});
