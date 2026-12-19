<script setup lang="ts">
import { computed, ref } from 'vue';

const props = defineProps<{ start: number; label: string }>();
const count = ref(props.start);
const doubled = computed(() => count.value * 2);
defineExpose({ increment: () => count.value++ });
</script>

<template>
  <button class="counter">{{ label }}: {{ count }} ({{ doubled }})</button>
</template>
