<script lang="ts">
	import type { Snippet } from 'svelte';
	import { goto } from '$app/navigation';
	import { auth } from '$lib/stores/auth.svelte';
	import { theme } from '$lib/stores/theme.svelte';
	import Icon from '$lib/components/Icon.svelte';

	let { children }: { children: Snippet } = $props();

	async function doLogout() {
		await auth.logout();
		goto('/masuk');
	}
</script>

<div class="portal-shell">
	<header class="portal-bar glass no-print">
		<div class="pb-inner">
			<a href="/portal" class="pb-brand">
				<span class="brand-mark" aria-hidden="true">
					<svg width="16" height="16" viewBox="0 0 24 24" fill="none">
						<rect x="4" y="4" width="7" height="7" rx="1.5" fill="currentColor" />
						<rect x="13" y="4" width="7" height="7" rx="1.5" fill="currentColor" opacity="0.45" />
						<rect x="4" y="13" width="7" height="7" rx="1.5" fill="currentColor" opacity="0.45" />
						<rect x="13" y="13" width="7" height="7" rx="1.5" fill="currentColor" />
					</svg>
				</span>
				<span>
					<strong>Kosan</strong>
					<span class="muted"> · Portal penyewa</span>
				</span>
			</a>
			<div class="pb-actions">
				<button type="button" class="btn btn-ghost btn-icon btn-sm" onclick={() => theme.toggle()} aria-label="Ganti tema">
					<Icon name={theme.mode === 'dark' ? 'sun' : 'moon'} size={16} />
				</button>
				<button type="button" class="btn btn-ghost btn-sm" onclick={doLogout}>
					<Icon name="logout" size={16} />
					<span>Keluar</span>
				</button>
			</div>
		</div>
	</header>

	<main class="portal-main">
		{@render children()}
	</main>
</div>

<style>
	.portal-shell { min-height: 100vh; background: var(--bg); }
	.portal-bar {
		position: sticky;
		top: 0;
		z-index: 30;
		height: 60px;
		border-top: 0;
		border-left: 0;
		border-right: 0;
		box-shadow: none;
	}
	.pb-inner {
		max-width: 1080px;
		height: 100%;
		margin: 0 auto;
		padding: 0 var(--s-5);
		display: flex;
		align-items: center;
		justify-content: space-between;
	}
	.pb-brand { display: flex; align-items: center; gap: 10px; font-size: 15px; }
	.brand-mark {
		width: 30px;
		height: 30px;
		border-radius: 8px;
		background: var(--accent);
		color: var(--accent-text);
		display: flex;
		align-items: center;
		justify-content: center;
	}
	.pb-actions { display: flex; align-items: center; gap: 6px; }
	.portal-main { max-width: 1080px; margin: 0 auto; padding: var(--s-6) var(--s-5) var(--s-12); }
</style>
