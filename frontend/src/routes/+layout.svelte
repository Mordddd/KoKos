<script lang="ts">
	import '$lib/styles/tokens.css';
	import '$lib/styles/app.css';
	import { onMount } from 'svelte';
	import { page } from '$app/stores';
	import { goto } from '$app/navigation';
	import { auth } from '$lib/stores/auth.svelte';
	import { theme } from '$lib/stores/theme.svelte';
	import AppShell from '$lib/components/AppShell.svelte';
	import ToastHost from '$lib/components/ToastHost.svelte';

	let { children } = $props();

	const path = $derived($page.url.pathname);
	const isLogin = $derived(path.startsWith('/masuk'));
	const isPortal = $derived(path.startsWith('/portal'));

	onMount(async () => {
		theme.init();
		await auth.load();
	});

	$effect(() => {
		if (!auth.loaded) return;
		if (!auth.user && !isLogin) {
			goto('/masuk');
		} else if (auth.user && isLogin) {
			goto(auth.isTenant ? '/portal' : '/');
		} else if (auth.user && auth.isTenant && !isPortal) {
			goto('/portal');
		} else if (auth.user && auth.isStaff && isPortal) {
			goto('/');
		}
	});
</script>

{#if !auth.loaded}
	<div class="boot">
		<div class="boot-mark">Kosan</div>
	</div>
{:else if isLogin}
	{@render children()}
{:else if isPortal}
	{#if auth.user?.role === 'tenant'}
		{@render children()}
	{/if}
{:else if auth.user && auth.isStaff}
	<AppShell>
		{@render children()}
	</AppShell>
{/if}

<ToastHost />

<style>
	.boot {
		min-height: 100vh;
		display: flex;
		align-items: center;
		justify-content: center;
		background: var(--bg);
		color: var(--text-muted);
		font-size: 14px;
		font-weight: 500;
	}
</style>
