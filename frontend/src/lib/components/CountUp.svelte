<script lang="ts">
	import { onMount } from 'svelte';

	type Props = {
		value: number;
		format: (n: number) => string;
		duration?: number;
	};

	let { value, format, duration = 420 }: Props = $props();
	let shown = $state(0);
	let initialized = false;

	$effect(() => {
		const target = value;
		if (typeof window === 'undefined') {
			shown = target;
			return;
		}
		const reduced = window.matchMedia('(prefers-reduced-motion: reduce)').matches;
		if (reduced || !initialized) {
			shown = target;
			initialized = true;
			return;
		}
		const start = shown;
		const diff = target - start;
		if (diff === 0) return;
		const t0 = performance.now();
		let raf = 0;
		const step = (now: number) => {
			const p = Math.min(1, (now - t0) / duration);
			const eased = 1 - Math.pow(1 - p, 3);
			shown = Math.round(start + diff * eased);
			if (p < 1) raf = requestAnimationFrame(step);
		};
		raf = requestAnimationFrame(step);
		return () => cancelAnimationFrame(raf);
	});

	onMount(() => {
		shown = value;
		initialized = true;
	});
</script>

<span class="num">{format(shown)}</span>
