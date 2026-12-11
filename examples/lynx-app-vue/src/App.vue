<script setup lang="ts">
import { ref } from 'vue'
const taps = ref(0)
</script>

<template>
  <view class="App">
    <text class="Title">Vue v3</text>
    <text class="Subtitle">Vue Lynx, served by lynx-ota</text>
    <view class="Button" @tap="taps++">
      <text class="ButtonText">Taps: {{ taps }}</text>
    </view>
  </view>
</template>
