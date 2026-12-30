<script lang="ts">
	import IconifyIcon, { addCollection } from '@iconify/svelte';
	import solarData from '$lib/data/solar-icons.json';

	addCollection(solarData as never);

	type Props = {
		name: keyof typeof solarData.icons & string;
		size?: number;
		class?: string;
	};

	let { name, size = 18, class: cls = '' }: Props = $props();
</script>

<span class="ico {cls}" style="width:{size}px;height:{size}px" aria-hidden="true">
	<IconifyIcon icon={`kosan-solar:${name}`} width={size} height={size} />
</span>

<style>
	.ico {
		display: inline-flex;
		align-items: center;
		justify-content: center;
		flex-shrink: 0;
		line-height: 0;
		color: currentColor;
	}
</style>
