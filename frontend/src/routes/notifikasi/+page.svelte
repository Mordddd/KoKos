<script lang="ts">
	import { onMount } from 'svelte';
	import { page as pageStore } from '$app/stores';
	import { api } from '$lib/api';
	import { toast } from '$lib/stores/toast.svelte';
	import { rupiah, dateId, dateTimeId } from '$lib/format';
	import Icon from '$lib/components/Icon.svelte';
	import RoomTag from '$lib/components/RoomTag.svelte';
	import StatusBadge from '$lib/components/StatusBadge.svelte';
	import EmptyState from '$lib/components/EmptyState.svelte';

	type Notif = { id: number; kind: string; title: string; body: string; link: string | null; read_at: string | null; created_at: string };
	type ReminderItem = {
		invoice_id: number;
		invoice_number: string;
		tenant_name: string;
		tenant_phone: string | null;
		property_name: string;
		room_number: string;
		period_label: string;
		due_date: string;
		days_diff: number;
		remaining: number;
		kind: 'upcoming' | 'overdue';
		message: string;
		whatsapp_url: string | null;
		reminder_count: number;
		last_reminder_at: string | null;
	};
	type ReminderHistory = { id: number; invoice_number: string; tenant_name: string; room_number: string; kind: string; channel: string; created_by_name: string | null; created_at: string };
	type Activity = { id: number; detail: string; user_name: string | null; created_at: string };

	let tab = $state<'inbox' | 'reminders' | 'activity'>('inbox');
	let notifs = $state<Notif[]>([]);
	let unread = $state(0);
	let reminders = $state<ReminderItem[]>([]);
	let remHistory = $state<ReminderHistory[]>([]);
	let activities = $state<Activity[]>([]);

	async function loadAll() {
		const [n, r, rh, ac] = await Promise.all([
			api<{ items: Notif[]; unread_count: number }>('/notifications'),
			api<{ items: ReminderItem[] }>('/reminders'),
			api<{ items: ReminderHistory[] }>('/reminders/history?per_page=20'),
			api<{ items: Activity[] }>('/activity?per_page=30')
		]);
		notifs = n.items;
		unread = n.unread_count;
		reminders = r.items;
		remHistory = rh.items;
		activities = ac.items;
	}

	onMount(() => {
		const t = $pageStore.url.searchParams.get('tab');
		if (t === 'reminders' || t === 'activity') tab = t;
		loadAll();
	});

	async function markAllRead() {
		await api('/notifications/read', { method: 'POST', body: { all: true } });
		toast.ok('Semua notifikasi ditandai sudah dibaca');
		await loadAll();
	}

	async function markRead(id: number) {
		await api('/notifications/read', { method: 'POST', body: { id } });
		await loadAll();
	}

	async function sendReminder(item: ReminderItem, channel: 'whatsapp' | 'copy') {
		if (channel === 'copy') {
			await navigator.clipboard.writeText(item.message);
			toast.ok('Pesan pengingat disalin');
		} else {
			if (!item.whatsapp_url) {
				toast.error('Nomor WhatsApp penyewa belum tersedia');
				return;
			}
			window.open(item.whatsapp_url, '_blank', 'noopener');
			toast.ok('Tautan WhatsApp dibuka dan dicatat');
		}
		await api('/reminders', {
			method: 'POST',
			body: { invoice_id: item.invoice_id, kind: item.kind, channel, message: item.message }
		});
		await loadAll();
	}
</script>

<svelte:head>
	<title>Notifikasi & Pengingat — Kosan</title>
</svelte:head>

<div class="enter">
	<div class="page-head">
		<div>
			<h1>Notifikasi & pengingat</h1>
			<p class="page-sub">Pemberitahuan sistem, pengingat jatuh tempo WhatsApp, dan log aktivitas</p>
		</div>
		{#if tab === 'inbox' && unread > 0}
			<button type="button" class="btn btn-secondary" onclick={markAllRead}>Tandai semua dibaca</button>
		{/if}
	</div>

	<div class="tabs">
		<button type="button" class="tab" class:active={tab === 'inbox'} onclick={() => (tab = 'inbox')}>
			Kotak masuk <span class="tab-count">{unread}</span>
		</button>
		<button type="button" class="tab" class:active={tab === 'reminders'} onclick={() => (tab = 'reminders')}>
			Pengingat tagihan <span class="tab-count">{reminders.length}</span>
		</button>
		<button type="button" class="tab" class:active={tab === 'activity'} onclick={() => (tab = 'activity')}>
			Log aktivitas
		</button>
	</div>

	{#if tab === 'inbox'}
		<div class="card-flush">
			{#if notifs.length === 0}
				<EmptyState icon="bell" title="Tidak ada notifikasi" />
			{:else}
				{#each notifs as n}
					<div class="n-row" class:unread={!n.read_at}>
						<span class="n-dot" class:on={!n.read_at}></span>
						<div style="flex:1;min-width:0">
							<div style="font-weight:500">{n.title}</div>
							<div class="secondary" style="font-size:13px">{n.body}</div>
							<div class="muted" style="font-size:12px;margin-top:2px">{dateTimeId(n.created_at)}</div>
						</div>
						<div style="display:flex;gap:8px;align-items:center">
							{#if n.link}
								<a href={n.link} class="btn btn-secondary btn-sm" onclick={() => !n.read_at && markRead(n.id)}>Lihat</a>
							{/if}
							{#if !n.read_at}
								<button type="button" class="btn btn-ghost btn-sm" onclick={() => markRead(n.id)}>Dibaca</button>
							{/if}
						</div>
					</div>
				{/each}
			{/if}
		</div>
	{:else if tab === 'reminders'}
		<div class="callout" style="margin-bottom: var(--s-4)">
			<Icon name="info" size={16} />
			<span>Tombol WhatsApp hanya membuka tautan dengan pesan siap kirim. Pesan belum terkirim sebelum Anda menekan kirim di WhatsApp.</span>
		</div>

		{#if reminders.length === 0}
			<div class="card"><EmptyState icon="bell" title="Tidak ada tagihan yang perlu diingatkan" /></div>
		{:else}
			<div class="rem-list">
				{#each reminders as r}
					<div class="card rem-card">
						<div class="rc-top">
							<div style="display:flex;align-items:center;gap:10px;flex-wrap:wrap">
								<RoomTag number={r.room_number} />
								<strong style="font-weight:500">{r.tenant_name}</strong>
								<StatusBadge status={r.kind === 'overdue' ? 'overdue' : 'pending'} label={r.kind === 'overdue' ? `Terlambat ${Math.abs(r.days_diff)} hari` : `${r.days_diff} hari lagi`} />
							</div>
							<span class="mono" style="font-weight:500">{rupiah(r.remaining)}</span>
						</div>
						<p class="rem-msg">{r.message}</p>
						<div class="rc-foot">
							<span class="muted" style="font-size:12px">
								Jatuh tempo {dateId(r.due_date)}{r.reminder_count > 0 ? ` · Disiapkan ${r.reminder_count}x` : ''}
							</span>
							<div style="display:flex;gap:8px">
								<button type="button" class="btn btn-secondary btn-sm" onclick={() => sendReminder(r, 'copy')}>
									<Icon name="copy" size={14} />
									<span>Salin pesan</span>
								</button>
								<button type="button" class="btn btn-primary btn-sm" onclick={() => sendReminder(r, 'whatsapp')} disabled={!r.whatsapp_url}>
									<Icon name="external" size={14} />
									<span>WhatsApp</span>
								</button>
							</div>
						</div>
					</div>
				{/each}
			</div>
		{/if}

		{#if remHistory.length > 0}
			<div class="card-flush" style="margin-top:var(--s-6)">
				<div style="padding:var(--s-4) var(--s-5);border-bottom:1px solid var(--border)">
					<h2>Riwayat pengingat</h2>
				</div>
				<div class="table-wrap">
					<table class="data">
						<thead>
							<tr><th>Waktu</th><th>Penyewa</th><th>Kamar</th><th>Tagihan</th><th>Saluran</th><th>Oleh</th></tr>
						</thead>
						<tbody>
							{#each remHistory as h}
								<tr>
									<td class="secondary">{dateTimeId(h.created_at)}</td>
									<td>{h.tenant_name}</td>
									<td><RoomTag number={h.room_number} /></td>
									<td class="mono">{h.invoice_number}</td>
									<td>{h.channel === 'whatsapp' ? 'Tautan WhatsApp' : 'Salin teks'}</td>
									<td class="secondary">{h.created_by_name ?? '-'}</td>
								</tr>
							{/each}
						</tbody>
					</table>
				</div>
			</div>
		{/if}
	{:else}
		<div class="card-flush">
			<div class="table-wrap">
				<table class="data">
					<thead><tr><th>Waktu</th><th>Aktivitas</th><th>Oleh</th></tr></thead>
					<tbody>
						{#each activities as a}
							<tr>
								<td class="secondary" style="white-space:nowrap">{dateTimeId(a.created_at)}</td>
								<td>{a.detail}</td>
								<td class="secondary">{a.user_name ?? 'Sistem'}</td>
							</tr>
						{/each}
					</tbody>
				</table>
			</div>
		</div>
	{/if}
</div>

<style>
	.n-row { display: flex; align-items: flex-start; gap: var(--s-3); padding: var(--s-4) var(--s-5); border-bottom: 1px solid var(--border); }
	.n-row:last-child { border-bottom: 0; }
	.n-row.unread { background: var(--accent-soft); }
	.n-dot { width: 8px; height: 8px; border-radius: 999px; margin-top: 6px; background: transparent; flex-shrink: 0; }
	.n-dot.on { background: var(--accent); }
	.rem-list { display: flex; flex-direction: column; gap: var(--s-3); }
	.rem-card { display: flex; flex-direction: column; gap: var(--s-3); }
	.rc-top { display: flex; justify-content: space-between; align-items: center; gap: var(--s-3); flex-wrap: wrap; }
	.rem-msg { font-size: 13px; color: var(--text-secondary); padding: var(--s-3); background: var(--bg); border-radius: var(--r-md); border: 1px solid var(--border); }
	.rc-foot { display: flex; justify-content: space-between; align-items: center; gap: var(--s-3); flex-wrap: wrap; }
</style>
