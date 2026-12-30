<script lang="ts">
	import type { Snippet } from 'svelte';
	import { page } from '$app/stores';
	import { goto } from '$app/navigation';
	import { api, qs } from '$lib/api';
	import { auth } from '$lib/stores/auth.svelte';
	import { theme } from '$lib/stores/theme.svelte';
	import { initials, roleLabel, rupiah, periodId } from '$lib/format';
	import Icon from './Icon.svelte';
	import RoomTag from './RoomTag.svelte';

	let { children }: { children: Snippet } = $props();

	let mobileOpen = $state(false);
	let unread = $state(0);
	let searchOpen = $state(false);
	let searchQ = $state('');
	let searchTimer: ReturnType<typeof setTimeout> | null = null;
	let searchRes = $state<{
		properties: { id: number; name: string; city: string | null }[];
		rooms: { id: number; property_id: number; number: string; property_name: string; status: string }[];
		tenants: { id: number; name: string; room_number: string | null; property_name: string | null }[];
		invoices: { id: number; number: string; tenant_name: string; period: string; total: number }[];
	} | null>(null);

	type NavItem = {
		href: string;
		label: string;
		icon: Parameters<typeof Icon>[1]['name'];
		badge?: boolean;
	};

	const navGroups: { label: string; items: NavItem[] }[] = [
		{
			label: 'Operasional',
			items: [
				{ href: '/', label: 'Ringkasan', icon: 'home' },
				{ href: '/properti', label: 'Properti', icon: 'buildings' },
				{ href: '/kamar', label: 'Kamar', icon: 'bed' },
				{ href: '/penyewa', label: 'Penyewa', icon: 'users' }
			]
		},
		{
			label: 'Keuangan',
			items: [
				{ href: '/tagihan', label: 'Tagihan', icon: 'bill' },
				{ href: '/pembayaran', label: 'Pembayaran', icon: 'wallet' },
				{ href: '/pengeluaran', label: 'Pengeluaran', icon: 'moneyOut' },
				{ href: '/laporan', label: 'Laporan', icon: 'chart' }
			]
		},
		{
			label: 'Sistem',
			items: [
				{ href: '/notifikasi', label: 'Notifikasi', icon: 'bell', badge: true },
				{ href: '/pengaturan', label: 'Pengaturan', icon: 'settings' }
			]
		}
	];

	const hideTopCta = $derived(
		$page.url.pathname === '/' || $page.url.pathname === '/tagihan'
	);

	function isActive(href: string, pathname: string): boolean {
		if (href === '/') return pathname === '/';
		return pathname === href || pathname.startsWith(href + '/');
	}

	async function loadUnread() {
		try {
			const res = await api<{ unread_count: number }>('/notifications', { redirectOn401: false });
			unread = res.unread_count;
		} catch {
			// quiet
		}
	}

	$effect(() => {
		$page.url.pathname;
		mobileOpen = false;
		searchOpen = false;
		if (auth.isStaff) loadUnread();
	});

	function handleSearchInput(val: string) {
		searchQ = val;
		if (searchTimer) clearTimeout(searchTimer);
		if (val.trim().length < 2) {
			searchRes = null;
			return;
		}
		searchTimer = setTimeout(async () => {
			try {
				searchRes = await api('/search' + qs({ q: val.trim() }));
				searchOpen = true;
			} catch {
				searchRes = null;
			}
		}, 180);
	}

	function goResult(href: string) {
		searchOpen = false;
		searchQ = '';
		searchRes = null;
		goto(href);
	}

	async function doLogout() {
		await auth.logout();
		goto('/masuk');
	}

	const hasAnyResult = $derived(
		searchRes &&
			(searchRes.properties.length > 0 ||
				searchRes.rooms.length > 0 ||
				searchRes.tenants.length > 0 ||
				searchRes.invoices.length > 0)
	);
</script>

<div class="shell">
	<!-- Mobile backdrop -->
	{#if mobileOpen}
		<button
			type="button"
			class="sidebar-backdrop no-print"
			aria-label="Tutup menu"
			onclick={() => (mobileOpen = false)}
		></button>
	{/if}

	<!-- Sidebar -->
	<aside class="sidebar no-print" class:open={mobileOpen} aria-label="Navigasi utama">
		<div class="brand">
			<a href="/" class="brand-link">
				<span class="brand-mark" aria-hidden="true">
					<svg width="16" height="16" viewBox="0 0 24 24" fill="none">
						<rect x="4" y="4" width="7" height="7" rx="1.5" fill="currentColor" />
						<rect x="13" y="4" width="7" height="7" rx="1.5" fill="currentColor" opacity="0.45" />
						<rect x="4" y="13" width="7" height="7" rx="1.5" fill="currentColor" opacity="0.45" />
						<rect x="13" y="13" width="7" height="7" rx="1.5" fill="currentColor" />
					</svg>
				</span>
				<span class="brand-text">
					<span class="brand-name">Kosan</span>
					<span class="brand-org truncate">{auth.user?.organization_name ?? 'Pengelola Kos'}</span>
				</span>
			</a>
			<button
				type="button"
				class="btn btn-ghost btn-icon btn-sm close-mob"
				onclick={() => (mobileOpen = false)}
				aria-label="Tutup navigasi"
			>
				<Icon name="close" size={18} />
			</button>
		</div>

		<nav class="nav">
			{#each navGroups as group}
				<div class="nav-group">
					<div class="nav-label">{group.label}</div>
					{#each group.items as item}
						{@const active = isActive(item.href, $page.url.pathname)}
						<a href={item.href} class="nav-item" class:active>
							<Icon name={item.icon} size={18} />
							<span class="nav-text">{item.label}</span>
							{#if item.badge && unread > 0}
								<span class="nav-count mono">{unread}</span>
							{/if}
						</a>
					{/each}
				</div>
			{/each}
		</nav>

		<div class="sidebar-foot">
			<div class="user-card">
				<span class="avatar">{initials(auth.user?.name ?? 'K')}</span>
				<div class="user-info">
					<div class="user-name truncate">{auth.user?.name ?? ''}</div>
					<div class="user-role">{roleLabel(auth.user?.role ?? '')}</div>
				</div>
			</div>
			<div class="foot-actions">
				<button
					type="button"
					class="btn btn-ghost btn-sm foot-btn"
					onclick={() => theme.toggle()}
					title={theme.mode === 'dark' ? 'Mode terang' : 'Mode gelap'}
				>
					<Icon name={theme.mode === 'dark' ? 'sun' : 'moon'} size={16} />
					<span>{theme.mode === 'dark' ? 'Terang' : 'Gelap'}</span>
				</button>
				<button type="button" class="btn btn-ghost btn-sm foot-btn" onclick={doLogout}>
					<Icon name="logout" size={16} />
					<span>Keluar</span>
				</button>
			</div>
		</div>
	</aside>

	<!-- Main column -->
	<div class="shell-main">
		<header class="topbar glass no-print">
			<div class="topbar-left">
				<button
					type="button"
					class="btn btn-ghost btn-icon btn-sm menu-btn"
					onclick={() => (mobileOpen = true)}
					aria-label="Buka menu"
				>
					<Icon name="menu" size={20} />
				</button>

				<div class="global-search">
					<span class="gs-ico"><Icon name="search" size={16} /></span>
					<input
						type="search"
						class="gs-input"
						placeholder="Cari penyewa, kamar, atau tagihan"
						value={searchQ}
						oninput={(e) => handleSearchInput((e.currentTarget as HTMLInputElement).value)}
						onfocus={() => {
							if (searchRes) searchOpen = true;
						}}
						onblur={() => setTimeout(() => (searchOpen = false), 180)}
					/>
					{#if searchOpen && searchRes}
						<div class="search-pop glass-panel">
							{#if !hasAnyResult}
								<div class="sp-empty">Tidak ada hasil untuk "{searchQ}"</div>
							{:else}
								{#if searchRes.tenants.length}
									<div class="sp-group">
										<div class="sp-label">Penyewa</div>
										{#each searchRes.tenants as t}
											<button type="button" class="sp-item" onmousedown={() => goResult(`/penyewa/${t.id}`)}>
												<span>{t.name}</span>
												<span class="muted mono">{t.room_number ?? '-'}</span>
											</button>
										{/each}
									</div>
								{/if}
								{#if searchRes.invoices.length}
									<div class="sp-group">
										<div class="sp-label">Tagihan</div>
										{#each searchRes.invoices as inv}
											<button type="button" class="sp-item" onmousedown={() => goResult(`/tagihan/${inv.id}`)}>
												<span class="truncate">{inv.tenant_name} · {periodId(inv.period)}</span>
												<span class="muted mono">{rupiah(inv.total)}</span>
											</button>
										{/each}
									</div>
								{/if}
								{#if searchRes.rooms.length}
									<div class="sp-group">
										<div class="sp-label">Kamar</div>
										{#each searchRes.rooms as r}
											<button type="button" class="sp-item" onmousedown={() => goResult(`/properti/${r.property_id}`)}>
												<RoomTag number={r.number} status={r.status} />
												<span class="muted">{r.property_name}</span>
											</button>
										{/each}
									</div>
								{/if}
								{#if searchRes.properties.length}
									<div class="sp-group">
										<div class="sp-label">Properti</div>
										{#each searchRes.properties as pr}
											<button type="button" class="sp-item" onmousedown={() => goResult(`/properti/${pr.id}`)}>
												<span>{pr.name}</span>
												<span class="muted">{pr.city ?? ''}</span>
											</button>
										{/each}
									</div>
								{/if}
							{/if}
						</div>
					{/if}
				</div>
			</div>

			<div class="topbar-right">
				<a href="/notifikasi" class="btn btn-ghost btn-icon btn-sm notif-btn" aria-label="Notifikasi">
					<Icon name="bell" size={18} />
					{#if unread > 0}
						<span class="notif-dot" aria-hidden="true"></span>
					{/if}
				</a>
				{#if !hideTopCta}
					<a href="/tagihan?new=1" class="btn btn-primary btn-sm top-cta">
						<Icon name="plus" size={16} />
						<span>Buat tagihan</span>
					</a>
				{/if}
			</div>
		</header>

		<main class="content">
			{@render children()}
		</main>
	</div>

	<!-- Compact mobile bottom bar -->
	<nav class="mobile-nav glass no-print" aria-label="Navigasi cepat">
		{#each [
			{ href: '/', label: 'Ringkasan', icon: 'home' as const },
			{ href: '/kamar', label: 'Kamar', icon: 'bed' as const },
			{ href: '/tagihan', label: 'Tagihan', icon: 'bill' as const },
			{ href: '/pembayaran', label: 'Bayar', icon: 'wallet' as const },
			{ href: '/penyewa', label: 'Penyewa', icon: 'users' as const }
		] as item}
			{@const active = isActive(item.href, $page.url.pathname)}
			<a href={item.href} class="mob-item" class:active>
				<Icon name={item.icon} size={20} />
				<span>{item.label}</span>
			</a>
		{/each}
	</nav>
</div>

<style>
	.shell {
		display: flex;
		min-height: 100vh;
		background: var(--bg);
	}
	.sidebar {
		position: fixed;
		inset: 0 auto 0 0;
		width: var(--sidebar-w);
		display: flex;
		flex-direction: column;
		padding: var(--s-4);
		background: var(--surface);
		border-right: 1px solid var(--border);
		z-index: 40;
		transition: transform var(--dur-med) var(--ease);
	}
	.brand {
		display: flex;
		align-items: center;
		justify-content: space-between;
		gap: var(--s-2);
		padding: var(--s-1) var(--s-2) var(--s-4);
	}
	.brand-link {
		display: flex;
		align-items: center;
		gap: var(--s-3);
		min-width: 0;
	}
	.brand-mark {
		width: 32px;
		height: 32px;
		border-radius: 8px;
		background: var(--accent);
		color: var(--accent-text);
		display: flex;
		align-items: center;
		justify-content: center;
		flex-shrink: 0;
	}
	.brand-text {
		display: flex;
		flex-direction: column;
		min-width: 0;
	}
	.brand-name {
		font-size: 16px;
		font-weight: 600;
		line-height: 1.15;
		color: var(--text);
	}
	.brand-org {
		font-size: 12px;
		color: var(--text-muted);
		line-height: 1.3;
	}
	.close-mob {
		display: none;
	}
	.nav {
		flex: 1;
		overflow-y: auto;
		display: flex;
		flex-direction: column;
		gap: var(--s-5);
		padding-top: var(--s-2);
	}
	.nav-group {
		display: flex;
		flex-direction: column;
		gap: 2px;
	}
	.nav-label {
		font-size: 12px;
		font-weight: 500;
		color: var(--text-muted);
		padding: 0 var(--s-2) var(--s-2);
	}
	.nav-item {
		display: flex;
		align-items: center;
		gap: 10px;
		height: 36px;
		padding: 0 10px;
		border-radius: var(--r-md);
		color: var(--text-secondary);
		font-size: 14px;
		font-weight: 400;
		transition: background-color var(--dur-fast) var(--ease), color var(--dur-fast) var(--ease);
	}
	.nav-item:hover {
		background: var(--surface-hover);
		color: var(--text);
	}
	.nav-item.active {
		background: var(--bg-subtle);
		color: var(--text);
		font-weight: 500;
		box-shadow: inset 0 0 0 1px var(--border);
	}
	.nav-text {
		flex: 1;
	}
	.nav-count {
		font-size: 11px;
		color: var(--accent-ink);
		background: var(--accent-soft);
		padding: 2px 6px;
		border-radius: 5px;
		line-height: 1.2;
	}
	.sidebar-foot {
		margin-top: var(--s-4);
		padding-top: var(--s-3);
		border-top: 1px solid var(--border);
		display: flex;
		flex-direction: column;
		gap: var(--s-2);
	}
	.user-card {
		display: flex;
		align-items: center;
		gap: var(--s-2);
		padding: var(--s-1) var(--s-2);
	}
	.avatar {
		width: 32px;
		height: 32px;
		border-radius: 8px;
		background: var(--bg-subtle);
		border: 1px solid var(--border);
		color: var(--text-secondary);
		font-size: 12px;
		font-weight: 500;
		display: flex;
		align-items: center;
		justify-content: center;
		flex-shrink: 0;
	}
	.user-info {
		min-width: 0;
	}
	.user-name {
		font-size: 13px;
		font-weight: 500;
		color: var(--text);
		line-height: 1.25;
	}
	.user-role {
		font-size: 12px;
		color: var(--text-muted);
		line-height: 1.25;
	}
	.foot-actions {
		display: grid;
		grid-template-columns: 1fr 1fr;
		gap: var(--s-1);
	}
	.foot-btn {
		justify-content: flex-start;
		padding: 0 var(--s-2);
		font-size: 13px;
		white-space: nowrap;
	}

	.shell-main {
		flex: 1;
		margin-left: var(--sidebar-w);
		min-width: 0;
		display: flex;
		flex-direction: column;
	}
	.topbar {
		position: sticky;
		top: 0;
		z-index: 30;
		height: var(--topbar-h);
		padding: 0 var(--s-6);
		display: flex;
		align-items: center;
		justify-content: space-between;
		gap: var(--s-4);
		border-top: 0;
		border-left: 0;
		border-right: 0;
		box-shadow: none;
	}
	.topbar-left {
		display: flex;
		align-items: center;
		gap: var(--s-2);
		flex: 1;
		min-width: 0;
	}
	.menu-btn {
		display: none;
	}
	.global-search {
		position: relative;
		width: 100%;
		max-width: 360px;
	}
	.gs-ico {
		position: absolute;
		left: 10px;
		top: 50%;
		transform: translateY(-50%);
		color: var(--text-muted);
		display: flex;
		pointer-events: none;
	}
	.gs-input {
		width: 100%;
		height: 36px;
		padding: 0 var(--s-3) 0 34px;
		border-radius: var(--r-md);
		border: 1px solid var(--border);
		background: var(--surface-raised);
		font-size: 13px;
		color: var(--text);
		transition: border-color var(--dur-fast) var(--ease), box-shadow var(--dur-fast) var(--ease);
	}
	.gs-input::placeholder {
		color: var(--text-muted);
	}
	.gs-input:focus {
		outline: none;
		border-color: var(--accent);
		box-shadow: 0 0 0 3px var(--accent-soft);
	}
	.search-pop {
		position: absolute;
		top: calc(100% + 6px);
		left: 0;
		right: 0;
		z-index: 50;
		padding: var(--s-2);
		max-height: 380px;
		overflow-y: auto;
	}
	.sp-group {
		padding: var(--s-1) 0;
	}
	.sp-label {
		font-size: 11px;
		font-weight: 500;
		color: var(--text-muted);
		padding: 4px 8px;
	}
	.sp-item {
		width: 100%;
		display: flex;
		align-items: center;
		justify-content: space-between;
		gap: var(--s-2);
		padding: 8px;
		border: 0;
		background: transparent;
		border-radius: 8px;
		font-size: 13px;
		text-align: left;
		transition: background-color var(--dur-fast) var(--ease);
	}
	.sp-item:hover {
		background: var(--surface-hover);
	}
	.sp-empty {
		padding: var(--s-4);
		font-size: 13px;
		color: var(--text-muted);
		text-align: center;
	}
	.topbar-right {
		display: flex;
		align-items: center;
		gap: var(--s-2);
	}
	.notif-btn {
		position: relative;
	}
	.notif-dot {
		position: absolute;
		top: 6px;
		right: 7px;
		width: 7px;
		height: 7px;
		border-radius: 999px;
		background: var(--overdue);
		border: 1.5px solid var(--surface-raised);
	}

	.content {
		flex: 1;
		width: 100%;
		max-width: 1380px;
		margin: 0 auto;
		padding: var(--s-6) var(--s-8) var(--s-10);
	}

	.sidebar-backdrop,
	.mobile-nav {
		display: none;
	}

	@media (max-width: 960px) {
		.sidebar {
			transform: translateX(-100%);
		}
		.sidebar.open {
			transform: translateX(0);
			box-shadow: var(--shadow-lg);
		}
		.sidebar-backdrop {
			display: block;
			position: fixed;
			inset: 0;
			z-index: 35;
			border: 0;
			background: rgba(25, 28, 24, 0.35);
		}
		.close-mob,
		.menu-btn {
			display: inline-flex;
		}
		.shell-main {
			margin-left: 0;
		}
		.topbar {
			padding: 0 var(--s-4);
		}
		.content {
			padding: var(--s-5) var(--s-4) 88px;
		}
		.top-cta span {
			display: none;
		}
		.top-cta {
			width: 36px;
			padding: 0;
		}
		.mobile-nav {
			display: grid;
			grid-template-columns: repeat(5, 1fr);
			position: fixed;
			inset: auto 0 0 0;
			height: 64px;
			z-index: 32;
			border-bottom: 0;
			border-left: 0;
			border-right: 0;
			padding: 4px 4px env(safe-area-inset-bottom, 0);
		}
		.mob-item {
			display: flex;
			flex-direction: column;
			align-items: center;
			justify-content: center;
			gap: 2px;
			font-size: 11px;
			color: var(--text-muted);
			border-radius: 8px;
		}
		.mob-item.active {
			color: var(--accent-ink);
			font-weight: 500;
		}
	}
</style>
