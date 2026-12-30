<script lang="ts">
	type Props = {
		height?: string;
		width?: string;
		radius?: string;
	};
	let { height = '16px', width = '100%', radius = '8px' }: Props = $props();
</script>

<div class="skel" style="height:{height};width:{width};border-radius:{radius}" aria-hidden="true"></div>

<style>
	.skel {
		background: var(--bg-subtle);
		opacity: 0.8;
	}
</style>
