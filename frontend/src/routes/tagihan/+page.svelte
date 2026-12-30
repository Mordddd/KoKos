<script lang="ts">
	import { onMount } from 'svelte';
	import { page as pageStore } from '$app/stores';
	import { api, qs } from '$lib/api';
	import { toast } from '$lib/stores/toast.svelte';
	import { rupiah, dateId, periodId, currentPeriod } from '$lib/format';
	import Icon from '$lib/components/Icon.svelte';
	import RoomTag from '$lib/components/RoomTag.svelte';
	import StatusBadge from '$lib/components/StatusBadge.svelte';
	import Pagination from '$lib/components/Pagination.svelte';
	import Modal from '$lib/components/Modal.svelte';
	import EmptyState from '$lib/components/EmptyState.svelte';
	import Skeleton from '$lib/components/Skeleton.svelte';

	type InvoiceRow = {
		id: number;
		number: string;
		tenant_name: string;
		property_name: string;
		room_number: string;
		period: string;
		due_date: string;
		total: number;
		paid: number;
		state: string;
	};

	type PlanLine = {
		tenant_id: number;
		tenant_name: string;
		room_number: string;
		property_name: string;
		due_date: string;
		ok: boolean;
		reason: string | null;
		result: { total: number; subtotal: number; previous_balance: number } | null;
	};

	let items = $state<InvoiceRow[]>([]);
	let counts = $state<Record<string, { count: number; outstanding?: number }>>({});
	let total = $state(0);
	let page = $state(1);
	let perPage = 15;
	let loading = $state(true);

	let properties = $state<{ id: number; name: string }[]>([]);
	let status = $state('');
	let period = $state('');
	let propertyId = $state('');
	let q = $state('');

	// Bulk generator modal
	let genOpen = $state(false);
	let genPeriod = $state(currentPeriod());
	let genProp = $state('');
	let genIssue = $state(false);
	let genCarry = $state(false);
	let genPreview = $state<{ period_label: string; ready_count: number; total: number; lines: PlanLine[] } | null>(null);
	let genSelected = $state<Record<number, boolean>>({});
	let genBusy = $state(false);

	async function load() {
		loading = true;
		try {
			const res = await api<{ items: InvoiceRow[]; total: number; counts: typeof counts }>(
				'/invoices' + qs({ status, period, property_id: propertyId, q, page, per_page: perPage })
			);
			items = res.items;
			total = res.total;
			counts = res.counts;
		} catch (e: unknown) {
			toast.error(e instanceof Error ? e.message : 'Gagal memuat tagihan');
		} finally {
			loading = false;
		}
	}

	onMount(async () => {
		const sp = $pageStore.url.searchParams;
		if (sp.get('status')) status = sp.get('status') ?? '';
		properties = await api('/properties');
		await load();
		if (sp.get('new') === '1') openGenerator();
	});

	async function openGenerator() {
		genOpen = true;
		genPreview = null;
		await runPreview();
	}

	async function runPreview() {
		genBusy = true;
		try {
			const res = await api<typeof genPreview>('/invoices/preview', {
				method: 'POST',
				body: {
					period: genPeriod,
					property_id: genProp ? Number(genProp) : undefined,
					issue: genIssue,
					carry_balance: genCarry
				}
			});
			genPreview = res;
			const sel: Record<number, boolean> = {};
			for (const l of res?.lines ?? []) {
				sel[l.tenant_id] = l.ok;
			}
			genSelected = sel;
		} catch (e: unknown) {
			toast.error(e instanceof Error ? e.message : 'Gagal membuat pratinjau');
		} finally {
			genBusy = false;
		}
	}

	async function submitGenerate() {
		const ids = Object.entries(genSelected)
			.filter(([, v]) => v)
			.map(([k]) => Number(k));
		if (ids.length === 0) {
			toast.error('Pilih minimal satu penyewa yang siap ditagih');
			return;
		}
		genBusy = true;
		try {
			const res = await api<{ created: unknown[]; skipped: unknown[] }>('/invoices/generate', {
				method: 'POST',
				body: {
					period: genPeriod,
					property_id: genProp ? Number(genProp) : undefined,
					tenant_ids: ids,
					issue: genIssue,
					carry_balance: genCarry
				}
			});
			toast.ok(`${res.created.length} tagihan berhasil dibuat`);
			genOpen = false;
			period = '';
			status = '';
			page = 1;
			await load();
		} catch (e: unknown) {
			toast.error(e instanceof Error ? e.message : 'Gagal membuat tagihan');
		} finally {
			genBusy = false;
		}
	}

	const tabs = [
		{ id: '', label: 'Semua', countKey: 'all' },
		{ id: 'overdue', label: 'Terlambat', countKey: 'overdue' },
		{ id: 'partial', label: 'Sebagian', countKey: 'partial' },
		{ id: 'unpaid', label: 'Belum dibayar', countKey: 'unpaid' },
		{ id: 'draft', label: 'Draf', countKey: 'draft' },
		{ id: 'paid', label: 'Lunas', countKey: 'paid' },
		{ id: 'cancelled', label: 'Batal', countKey: 'cancelled' }
	];
</script>

<svelte:head>
	<title>Tagihan — Kosan</title>
</svelte:head>

<div class="enter">
	<div class="page-head">
		<div>
			<h1>Tagihan</h1>
			<p class="page-sub">Buat tagihan bulanan massal atau per penyewa dengan snapshot tarif otomatis</p>
		</div>
		<div class="page-actions">
			<button type="button" class="btn btn-primary" onclick={openGenerator}>
				<Icon name="plus" size={16} />
				<span>Buat tagihan bulanan</span>
			</button>
		</div>
	</div>

	<div class="tabs">
		{#each tabs as t}
			<button
				type="button"
				class="tab"
				class:active={status === t.id}
				onclick={() => {
					status = t.id;
					page = 1;
					load();
				}}
			>
				<span>{t.label}</span>
				<span class="tab-count">{counts[t.countKey]?.count ?? 0}</span>
			</button>
		{/each}
	</div>

	<div class="toolbar">
		<div class="toolbar-group">
			<div class="search-box">
				<span class="search-ico"><Icon name="search" size={16} /></span>
				<input
					class="input"
					placeholder="Cari nomor, penyewa, atau kamar"
					bind:value={q}
					oninput={() => {
						page = 1;
						load();
					}}
				/>
			</div>
			<input
				type="month"
				class="input"
				style="width:168px;height:36px"
				bind:value={period}
				onchange={() => {
					page = 1;
					load();
				}}
			/>
			<select
				class="select"
				style="width:190px;height:36px"
				bind:value={propertyId}
				onchange={() => {
					page = 1;
					load();
				}}
			>
				<option value="">Semua properti</option>
				{#each properties as pr}
					<option value={String(pr.id)}>{pr.name}</option>
				{/each}
			</select>
			{#if period || propertyId || q || status}
				<button
					type="button"
					class="btn btn-ghost btn-sm"
					onclick={() => {
						period = '';
						propertyId = '';
						q = '';
						status = '';
						page = 1;
						load();
					}}
				>
					Reset
				</button>
			{/if}
		</div>
	</div>

	<div class="card-flush">
		{#if loading}
			<div style="padding: var(--s-5)"><Skeleton height="240px" /></div>
		{:else if items.length === 0}
			<EmptyState icon="bill" title="Tidak ada tagihan" description="Coba ubah filter atau buat tagihan bulanan baru." />
		{:else}
			<div class="table-wrap desktop-table">
				<table class="data">
					<thead>
						<tr>
							<th>Nomor</th>
							<th>Penyewa</th>
							<th>Kamar</th>
							<th>Periode</th>
							<th>Jatuh tempo</th>
							<th class="text-right">Total</th>
							<th class="text-right">Sisa</th>
							<th>Status</th>
						</tr>
					</thead>
					<tbody>
						{#each items as inv}
							{@const rem = Math.max(0, inv.total - inv.paid)}
							<tr>
								<td><a href="/tagihan/{inv.id}" class="mono row-link">{inv.number}</a></td>
								<td>
									<div style="font-weight:500">{inv.tenant_name}</div>
									<div class="muted" style="font-size:12px">{inv.property_name}</div>
								</td>
								<td><RoomTag number={inv.room_number} /></td>
								<td>{periodId(inv.period)}</td>
								<td class="secondary">{dateId(inv.due_date)}</td>
								<td class="text-right mono">{rupiah(inv.total)}</td>
								<td class="text-right mono" style="font-weight:500">{inv.state === 'cancelled' || inv.state === 'carried' ? '-' : rupiah(rem)}</td>
								<td><StatusBadge status={inv.state} /></td>
							</tr>
						{/each}
					</tbody>
				</table>
			</div>

			<div class="mobile-list">
				{#each items as inv}
					<a href="/tagihan/{inv.id}" class="mobile-row-card">
						<div class="mobile-row-top">
							<span style="font-weight:500">{inv.tenant_name}</span>
							<StatusBadge status={inv.state} />
						</div>
						<div class="mobile-row-meta">
							<span>{periodId(inv.period)} · Kamar {inv.room_number}</span>
							<span class="mono">{rupiah(inv.total)}</span>
						</div>
					</a>
				{/each}
			</div>

			<Pagination {page} {perPage} {total} onpage={(p) => { page = p; load(); }} />
		{/if}
	</div>
</div>

<Modal
	open={genOpen}
	title="Buat tagihan bulanan"
	subtitle="Sistem otomatis mencegah tagihan ganda untuk penyewa dan periode yang sama"
	width="xl"
	onclose={() => (genOpen = false)}
>
	<div class="gen-controls">
		<div class="field">
			<label for="g-period">Periode</label>
			<input id="g-period" type="month" class="input" bind:value={genPeriod} onchange={runPreview} />
		</div>
		<div class="field">
			<label for="g-prop">Properti</label>
			<select id="g-prop" class="select" bind:value={genProp} onchange={runPreview}>
				<option value="">Semua properti</option>
				{#each properties as pr}
					<option value={String(pr.id)}>{pr.name}</option>
				{/each}
			</select>
		</div>
		<label class="toggle-line">
			<input type="checkbox" bind:checked={genIssue} />
			<span>Langsung terbitkan (bukan draf)</span>
		</label>
		<label class="toggle-line">
			<input type="checkbox" bind:checked={genCarry} onchange={runPreview} />
			<span>Bawa sisa tagihan sebelumnya</span>
		</label>
	</div>

	{#if genBusy && !genPreview}
		<Skeleton height="180px" />
	{:else if genPreview}
		<div class="preview-meta">
			<span class="secondary">Periode <strong>{genPreview.period_label}</strong> · {genPreview.ready_count} siap dibuat</span>
			<span class="mono" style="font-weight:500">Total estimasi {rupiah(genPreview.total)}</span>
		</div>
		<div class="card-flush" style="max-height:340px;overflow-y:auto">
			<table class="data">
				<thead>
					<tr>
						<th style="width:40px"></th>
						<th>Penyewa</th>
						<th>Kamar</th>
						<th>Jatuh tempo</th>
						<th class="text-right">Nominal</th>
						<th>Keterangan</th>
					</tr>
				</thead>
				<tbody>
					{#each genPreview.lines as line}
						<tr style={!line.ok ? 'opacity:0.65' : ''}>
							<td>
								<input
									type="checkbox"
									disabled={!line.ok}
									bind:checked={genSelected[line.tenant_id]}
								/>
							</td>
							<td>
								<div style="font-weight:500">{line.tenant_name}</div>
								<div class="muted" style="font-size:12px">{line.property_name}</div>
							</td>
							<td><RoomTag number={line.room_number} /></td>
							<td>{dateId(line.due_date)}</td>
							<td class="text-right mono">{line.result ? rupiah(line.result.total) : '-'}</td>
							<td style="font-size:12px">
								{#if line.ok}
									<span class="tone-ok">Siap dibuat</span>
								{:else}
									<span class="tone-warn">{line.reason}</span>
								{/if}
							</td>
						</tr>
					{/each}
				</tbody>
			</table>
		</div>
	{/if}

	{#snippet footer()}
		<button type="button" class="btn btn-secondary" onclick={() => (genOpen = false)}>Batal</button>
		<button type="button" class="btn btn-primary" onclick={submitGenerate} disabled={genBusy || !genPreview || genPreview.ready_count === 0}>
			{genBusy ? 'Memproses...' : 'Buat tagihan terpilih'}
		</button>
	{/snippet}
</Modal>

<style>
	.row-link { font-weight: 500; }
	.row-link:hover { color: var(--accent-ink); text-decoration: underline; }
	.gen-controls {
		display: grid;
		grid-template-columns: 180px 220px 1fr 1fr;
		gap: var(--s-4);
		align-items: end;
		margin-bottom: var(--s-4);
	}
	.toggle-line {
		display: flex;
		align-items: center;
		gap: 8px;
		height: 38px;
		font-size: 13px;
		color: var(--text-secondary);
		cursor: pointer;
	}
	.preview-meta {
		display: flex;
		align-items: center;
		justify-content: space-between;
		margin-bottom: var(--s-3);
		font-size: 13px;
	}
	.tone-ok { color: var(--paid); }
	.tone-warn { color: var(--pending); }
	@media (max-width: 768px) {
		.gen-controls { grid-template-columns: 1fr; }
	}
</style>
