import { useState } from '@lynx-js/react';

import './App.css';

declare const OTA_LABEL: string;
declare const OTA_COLOR: string;
declare const OTA_MODE: string;

function maybeMisbehave() {
  if (OTA_MODE === 'throw') {
    throw new Error('lynx-ota test: broken release');
  }
  if (OTA_MODE === 'hang') {
    // Never reaches first screen, like a release that freezes on startup.
    for (;;) {}
  }
}

export function App() {
  maybeMisbehave();
  const [taps, setTaps] = useState(0);
  return (
    <view className="App" style={{ backgroundColor: OTA_COLOR }}>
      <text className="Title">{OTA_LABEL}</text>
      <text className="Subtitle">served by lynx-ota</text>
      <view className="Button" bindtap={() => setTaps((t) => t + 1)}>
        <text className="ButtonText">{`Taps: ${taps}`}</text>
      </view>
    </view>
  );
}
