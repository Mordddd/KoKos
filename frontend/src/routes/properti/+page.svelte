<script lang="ts">
	import { onMount } from 'svelte';
	import { api, ApiError } from '$lib/api';
	import { auth } from '$lib/stores/auth.svelte';
	import { toast } from '$lib/stores/toast.svelte';
	import { rupiah, chargeModeLabel } from '$lib/format';
	import Icon from '$lib/components/Icon.svelte';
	import Modal from '$lib/components/Modal.svelte';
	import EmptyState from '$lib/components/EmptyState.svelte';
	import Skeleton from '$lib/components/Skeleton.svelte';

	type Property = {
		id: number;
		name: string;
		address: string | null;
		city: string | null;
		notes: string | null;
		electricity_mode: 'included' | 'fixed' | 'metered';
		electricity_rate: number;
		water_mode: 'included' | 'fixed' | 'metered';
		water_rate: number;
		internet_fee: number;
		due_day: number;
		archived_at: string | null;
		room_count: number;
		occupied: number;
		available: number;
		maintenance: number;
		monthly_rent_roll: number;
	};

	let items = $state<Property[]>([]);
	let loading = $state(true);
	let showArchived = $state(false);
	let modalOpen = $state(false);
	let editing = $state<Property | null>(null);
	let busy = $state(false);
	let formErr = $state('');
	let fields = $state<Record<string, string>>({});

	let form = $state({
		name: '',
		address: '',
		city: '',
		notes: '',
		electricity_mode: 'metered',
		electricity_rate: 1500,
		water_mode: 'fixed',
		water_rate: 50000,
		internet_fee: 0,
		due_day: 10
	});

	async function load() {
		loading = true;
		try {
			items = await api<Property[]>(`/properties?archived=${showArchived}`);
		} catch (e: unknown) {
			toast.error(e instanceof Error ? e.message : 'Gagal memuat properti');
		} finally {
			loading = false;
		}
	}

	onMount(load);

	function openCreate() {
		editing = null;
		formErr = '';
		fields = {};
		form = {
			name: '',
			address: '',
			city: 'Yogyakarta',
			notes: '',
			electricity_mode: 'metered',
			electricity_rate: 1500,
			water_mode: 'fixed',
			water_rate: 50000,
			internet_fee: 100000,
			due_day: 10
		};
		modalOpen = true;
	}

	function openEdit(p: Property) {
		editing = p;
		formErr = '';
		fields = {};
		form = {
			name: p.name,
			address: p.address ?? '',
			city: p.city ?? '',
			notes: p.notes ?? '',
			electricity_mode: p.electricity_mode,
			electricity_rate: p.electricity_rate,
			water_mode: p.water_mode,
			water_rate: p.water_rate,
			internet_fee: p.internet_fee,
			due_day: p.due_day
		};
		modalOpen = true;
	}

	async function save(e: SubmitEvent) {
		e.preventDefault();
		busy = true;
		formErr = '';
		fields = {};
		const payload = {
			...form,
			electricity_rate: form.electricity_mode === 'included' ? 0 : Number(form.electricity_rate || 0),
			water_rate: form.water_mode === 'included' ? 0 : Number(form.water_rate || 0),
			internet_fee: Number(form.internet_fee || 0),
			due_day: Number(form.due_day || 10)
		};
		try {
			if (editing) {
				await api(`/properties/${editing.id}`, { method: 'PUT', body: payload });
				toast.ok('Properti diperbarui');
			} else {
				await api('/properties', { method: 'POST', body: payload });
				toast.ok('Properti baru ditambahkan');
			}
			modalOpen = false;
			await load();
		} catch (err) {
			if (err instanceof ApiError) {
				formErr = err.message;
				fields = err.fields;
			} else {
				formErr = 'Gagal menyimpan properti';
			}
		} finally {
			busy = false;
		}
	}
</script>

<svelte:head>
	<title>Properti — Kosan</title>
</svelte:head>

<div class="enter">
	<div class="page-head">
		<div>
			<h1>Properti</h1>
			<p class="page-sub">Atur daftar bangunan kos, skema tarif listrik dan air, serta tanggal jatuh tempo</p>
		</div>
		<div class="page-actions">
			<button
				type="button"
				class="btn btn-secondary"
				onclick={() => {
					showArchived = !showArchived;
					load();
				}}
			>
				<Icon name="archive" size={16} />
				<span>{showArchived ? 'Lihat aktif' : 'Arsip'}</span>
			</button>
			{#if auth.isOwner}
				<button type="button" class="btn btn-primary" onclick={openCreate}>
					<Icon name="plus" size={16} />
					<span>Tambah properti</span>
				</button>
			{/if}
		</div>
	</div>

	{#if loading}
		<div class="prop-grid">
			<Skeleton height="220px" radius="14px" />
			<Skeleton height="220px" radius="14px" />
		</div>
	{:else if items.length === 0}
		<div class="card">
			<EmptyState
				icon="buildings"
				title={showArchived ? 'Belum ada properti yang diarsipkan' : 'Belum ada properti kos'}
				description="Tambahkan bangunan kos pertama Anda untuk mulai mengelola kamar dan tagihan bulanan."
			>
				{#snippet action()}
					{#if auth.isOwner && !showArchived}
						<button type="button" class="btn btn-primary" onclick={openCreate}>Tambah properti</button>
					{/if}
				{/snippet}
			</EmptyState>
		</div>
	{:else}
		<div class="prop-grid">
			{#each items as prop}
				{@const pct = prop.room_count > 0 ? Math.round((prop.occupied / prop.room_count) * 100) : 0}
				<div class="card prop-card">
					<div class="pc-top">
						<div>
							<a href="/properti/{prop.id}" class="pc-title">{prop.name}</a>
							<p class="pc-addr">{prop.address ?? 'Alamat belum diisi'}{prop.city ? `, ${prop.city}` : ''}</p>
						</div>
						{#if auth.isOwner && !prop.archived_at}
							<button
								type="button"
								class="btn btn-ghost btn-icon btn-sm"
								onclick={() => openEdit(prop)}
								aria-label="Ubah {prop.name}"
							>
								<Icon name="edit" size={16} />
							</button>
						{/if}
					</div>

					<div class="occ-block">
						<div class="occ-head">
							<span class="secondary">Keterisian</span>
							<span class="mono">{prop.occupied}/{prop.room_count} kamar ({pct}%)</span>
						</div>
						<div class="occ-bar">
							<div class="occ-fill" style="width:{pct}%"></div>
						</div>
						<div class="occ-meta muted">
							<span>{prop.available} tersedia</span>
							{#if prop.maintenance > 0}
								<span>· {prop.maintenance} perbaikan</span>
							{/if}
						</div>
					</div>

					<div class="rate-row">
						<div class="rate-cell">
							<span class="muted">Listrik</span>
							<span>
								{chargeModeLabel(prop.electricity_mode)}
								{#if prop.electricity_mode !== 'included'}
									<span class="mono"> · {rupiah(prop.electricity_rate)}{prop.electricity_mode === 'metered' ? '/kWh' : ''}</span>
								{/if}
							</span>
						</div>
						<div class="rate-cell">
							<span class="muted">Air</span>
							<span>
								{chargeModeLabel(prop.water_mode)}
								{#if prop.water_mode !== 'included'}
									<span class="mono"> · {rupiah(prop.water_rate)}{prop.water_mode === 'metered' ? '/m³' : ''}</span>
								{/if}
							</span>
						</div>
						<div class="rate-cell">
							<span class="muted">Jatuh tempo</span>
							<span class="num">Tanggal {prop.due_day}</span>
						</div>
					</div>

					<div class="pc-foot">
						<div>
							<span class="muted" style="font-size:12px">Potensi sewa bulanan</span>
							<div class="mono" style="font-weight:500">{rupiah(prop.monthly_rent_roll)}</div>
						</div>
						<a href="/properti/{prop.id}" class="btn btn-secondary btn-sm">
							<span>Kelola kamar</span>
							<Icon name="arrowRight" size={14} />
						</a>
					</div>
				</div>
			{/each}
		</div>
	{/if}
</div>

<Modal
	open={modalOpen}
	title={editing ? 'Ubah properti' : 'Tambah properti baru'}
	subtitle="Perubahan tarif tidak memengaruhi tagihan yang sudah pernah dibuat"
	width="lg"
	onclose={() => (modalOpen = false)}
>
	<form id="prop-form" onsubmit={save} class="form-grid">
		{#if formErr}
			<div class="callout callout-error form-span-2">{formErr}</div>
		{/if}
		<div class="field form-span-2">
			<label for="p-name">Nama properti</label>
			<input id="p-name" class="input" bind:value={form.name} placeholder="Misal: Kos Cendana Putra" required />
			{#if fields.name}<span class="field-error">{fields.name}</span>{/if}
		</div>
		<div class="field">
			<label for="p-addr">Alamat</label>
			<input id="p-addr" class="input" bind:value={form.address} placeholder="Jl. Pandega Marta No. 18" />
		</div>
		<div class="field">
			<label for="p-city">Kota</label>
			<input id="p-city" class="input" bind:value={form.city} placeholder="Yogyakarta" />
		</div>

		<div class="field">
			<label for="p-emode">Metode tagih listrik</label>
			<select id="p-emode" class="select" bind:value={form.electricity_mode}>
				<option value="included">Termasuk sewa</option>
				<option value="fixed">Biaya tetap bulanan</option>
				<option value="metered">Sesuai pemakaian meteran (kWh)</option>
			</select>
		</div>
		<div class="field">
			<label for="p-erate">
				{form.electricity_mode === 'metered' ? 'Tarif listrik per kWh (Rp)' : 'Biaya listrik per bulan (Rp)'}
			</label>
			<input
				id="p-erate"
				type="number"
				min="0"
				class="input mono"
				bind:value={form.electricity_rate}
				disabled={form.electricity_mode === 'included'}
			/>
			{#if fields.electricity_rate}<span class="field-error">{fields.electricity_rate}</span>{/if}
		</div>

		<div class="field">
			<label for="p-wmode">Metode tagih air</label>
			<select id="p-wmode" class="select" bind:value={form.water_mode}>
				<option value="included">Termasuk sewa</option>
				<option value="fixed">Biaya tetap bulanan</option>
				<option value="metered">Sesuai pemakaian meteran (m³)</option>
			</select>
		</div>
		<div class="field">
			<label for="p-wrate">
				{form.water_mode === 'metered' ? 'Tarif air per m³ (Rp)' : 'Biaya air per bulan (Rp)'}
			</label>
			<input
				id="p-wrate"
				type="number"
				min="0"
				class="input mono"
				bind:value={form.water_rate}
				disabled={form.water_mode === 'included'}
			/>
			{#if fields.water_rate}<span class="field-error">{fields.water_rate}</span>{/if}
		</div>

		<div class="field">
			<label for="p-net">Biaya internet per bulan (Rp)</label>
			<input id="p-net" type="number" min="0" class="input mono" bind:value={form.internet_fee} />
		</div>
		<div class="field">
			<label for="p-due">Tanggal jatuh tempo (1–28)</label>
			<input id="p-due" type="number" min="1" max="28" class="input mono" bind:value={form.due_day} />
			{#if fields.due_day}<span class="field-error">{fields.due_day}</span>{/if}
		</div>

		<div class="field form-span-2">
			<label for="p-notes">Catatan</label>
			<textarea id="p-notes" class="textarea" rows="2" bind:value={form.notes} placeholder="Aturan jam malam, parkir, atau keterangan lain"></textarea>
		</div>
	</form>
	{#snippet footer()}
		<button type="button" class="btn btn-secondary" onclick={() => (modalOpen = false)}>Batal</button>
		<button type="submit" form="prop-form" class="btn btn-primary" disabled={busy}>
			{busy ? 'Menyimpan...' : editing ? 'Simpan perubahan' : 'Tambah properti'}
		</button>
	{/snippet}
</Modal>

<style>
	.prop-grid {
		display: grid;
		grid-template-columns: repeat(2, minmax(0, 1fr));
		gap: var(--s-4);
	}
	.prop-card {
		display: flex;
		flex-direction: column;
		gap: var(--s-4);
	}
	.pc-top {
		display: flex;
		align-items: flex-start;
		justify-content: space-between;
		gap: var(--s-3);
	}
	.pc-title {
		font-size: 18px;
		font-weight: 500;
		color: var(--text);
	}
	.pc-title:hover {
		color: var(--accent-ink);
	}
	.pc-addr {
		font-size: 13px;
		color: var(--text-muted);
		margin-top: 2px;
	}
	.occ-block {
		display: flex;
		flex-direction: column;
		gap: 6px;
	}
	.occ-head {
		display: flex;
		justify-content: space-between;
		font-size: 13px;
	}
	.occ-bar {
		height: 6px;
		background: var(--bg-subtle);
		border-radius: 99px;
		overflow: hidden;
	}
	.occ-fill {
		height: 100%;
		background: var(--accent);
		border-radius: 99px;
	}
	.occ-meta {
		font-size: 12px;
	}
	.rate-row {
		display: flex;
		flex-direction: column;
		gap: 6px;
		padding: var(--s-3);
		background: var(--bg);
		border-radius: var(--r-md);
		border: 1px solid var(--border);
		font-size: 13px;
	}
	.rate-cell {
		display: flex;
		justify-content: space-between;
		gap: var(--s-2);
	}
	.pc-foot {
		display: flex;
		align-items: center;
		justify-content: space-between;
		gap: var(--s-3);
		padding-top: var(--s-3);
		border-top: 1px solid var(--border);
	}
	@media (max-width: 900px) {
		.prop-grid {
			grid-template-columns: 1fr;
		}
	}
</style>
