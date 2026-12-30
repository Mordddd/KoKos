<script lang="ts">
	import { onMount } from 'svelte';
	import { goto } from '$app/navigation';
	import { api, qs, ApiError } from '$lib/api';
	import { toast } from '$lib/stores/toast.svelte';
	import { rupiah, dateId, todayIso } from '$lib/format';
	import Icon from '$lib/components/Icon.svelte';
	import RoomTag from '$lib/components/RoomTag.svelte';
	import StatusBadge from '$lib/components/StatusBadge.svelte';
	import Pagination from '$lib/components/Pagination.svelte';
	import Modal from '$lib/components/Modal.svelte';
	import EmptyState from '$lib/components/EmptyState.svelte';
	import Skeleton from '$lib/components/Skeleton.svelte';

	type TenantRow = {
		id: number;
		name: string;
		phone: string | null;
		email: string | null;
		occupation: string | null;
		archived_at: string | null;
		room_id: number | null;
		room_number: string | null;
		property_id: number | null;
		property_name: string | null;
		start_date: string | null;
		rent_amount: number | null;
		outstanding: number;
		overdue: number;
	};

	type AvailRoom = { id: number; number: string; property_name: string; monthly_rent: number };
	type Property = { id: number; name: string };

	let items = $state<TenantRow[]>([]);
	let total = $state(0);
	let page = $state(1);
	let perPage = 15;
	let loading = $state(true);
	let properties = $state<Property[]>([]);
	let availRooms = $state<AvailRoom[]>([]);

	let q = $state('');
	let status = $state('');
	let propertyId = $state('');
	let sort = $state('name');
	let dir = $state<'asc' | 'desc'>('asc');

	let addOpen = $state(false);
	let busy = $state(false);
	let fields = $state<Record<string, string>>({});
	let form = $state({
		name: '',
		phone: '',
		email: '',
		id_number: '',
		occupation: '',
		emergency_contact: '',
		notes: '',
		assign_room_id: '',
		start_date: todayIso()
	});

	async function load() {
		loading = true;
		try {
			const res = await api<{ items: TenantRow[]; total: number; page: number }>(
				'/tenants' + qs({ q, status, property_id: propertyId, sort, dir, page, per_page: perPage })
			);
			items = res.items;
			total = res.total;
		} catch (e: unknown) {
			toast.error(e instanceof Error ? e.message : 'Gagal memuat penyewa');
		} finally {
			loading = false;
		}
	}

	async function loadMeta() {
		properties = await api<Property[]>('/properties');
		availRooms = await api<AvailRoom[]>('/rooms?status=available');
	}

	onMount(async () => {
		await Promise.all([loadMeta(), load()]);
	});

	function toggleSort(col: string) {
		if (sort === col) dir = dir === 'asc' ? 'desc' : 'asc';
		else {
			sort = col;
			dir = 'asc';
		}
		page = 1;
		load();
	}

	function openAdd() {
		fields = {};
		form = {
			name: '',
			phone: '',
			email: '',
			id_number: '',
			occupation: '',
			emergency_contact: '',
			notes: '',
			assign_room_id: '',
			start_date: todayIso()
		};
		loadMeta();
		addOpen = true;
	}

	async function submit(e: SubmitEvent) {
		e.preventDefault();
		busy = true;
		fields = {};
		const body: Record<string, unknown> = {
			name: form.name,
			phone: form.phone,
			email: form.email,
			id_number: form.id_number,
			occupation: form.occupation,
			emergency_contact: form.emergency_contact,
			notes: form.notes
		};
		if (form.assign_room_id) {
			body.assign = {
				room_id: Number(form.assign_room_id),
				start_date: form.start_date
			};
		}
		try {
			const res = await api<{ id: number }>('/tenants', { method: 'POST', body });
			toast.ok('Penyewa baru ditambahkan');
			addOpen = false;
			goto(`/penyewa/${res.id}`);
		} catch (err) {
			if (err instanceof ApiError) {
				fields = err.fields;
				toast.error(err.message);
			}
		} finally {
			busy = false;
		}
	}
</script>

<svelte:head>
	<title>Penyewa — Kosan</title>
</svelte:head>

<div class="enter">
	<div class="page-head">
		<div>
			<h1>Penyewa</h1>
			<p class="page-sub">Kelola identitas penyewa, kamar yang ditempati, dan riwayat tunggakan</p>
		</div>
		<div class="page-actions">
			<button type="button" class="btn btn-primary" onclick={openAdd}>
				<Icon name="plus" size={16} />
				<span>Tambah penyewa</span>
			</button>
		</div>
	</div>

	<div class="tabs">
		{#each [
			{ id: '', label: 'Aktif' },
			{ id: 'owing', label: 'Ada tagihan' },
			{ id: 'overdue', label: 'Terlambat' },
			{ id: 'unassigned', label: 'Belum punya kamar' },
			{ id: 'archived', label: 'Arsip' }
		] as t}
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
				{t.label}
			</button>
		{/each}
	</div>

	<div class="toolbar">
		<div class="toolbar-group">
			<div class="search-box">
				<span class="search-ico"><Icon name="search" size={16} /></span>
				<input
					class="input"
					placeholder="Cari nama, telepon, atau kamar"
					bind:value={q}
					oninput={() => {
						page = 1;
						load();
					}}
				/>
			</div>
			<select
				class="select"
				style="width:200px;height:36px"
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
		</div>
		<span class="muted mono" style="font-size:12px">{total} penyewa</span>
	</div>

	<div class="card-flush">
		{#if loading}
			<div style="padding: var(--s-5)"><Skeleton height="220px" /></div>
		{:else if items.length === 0}
			<EmptyState icon="users" title="Tidak ada penyewa ditemukan" description="Ubah filter pencarian atau tambahkan penyewa baru." />
		{:else}
			<div class="table-wrap desktop-table">
				<table class="data">
					<thead>
						<tr>
							<th><button type="button" class="sort-btn" onclick={() => toggleSort('name')}>Nama</button></th>
							<th><button type="button" class="sort-btn" onclick={() => toggleSort('room')}>Kamar</button></th>
							<th><button type="button" class="sort-btn" onclick={() => toggleSort('property')}>Properti</button></th>
							<th>Kontak</th>
							<th><button type="button" class="sort-btn" onclick={() => toggleSort('start_date')}>Masuk</button></th>
							<th class="text-right"><button type="button" class="sort-btn" onclick={() => toggleSort('outstanding')}>Sisa tagihan</button></th>
						</tr>
					</thead>
					<tbody>
						{#each items as t}
							<tr>
								<td>
									<a href="/penyewa/{t.id}" class="row-link">{t.name}</a>
									{#if t.occupation}
										<div class="muted" style="font-size:12px">{t.occupation}</div>
									{/if}
								</td>
								<td>
									{#if t.room_number}
										<RoomTag number={t.room_number} status="occupied" />
									{:else}
										<span class="muted">Belum ditempatkan</span>
									{/if}
								</td>
								<td class="secondary">{t.property_name ?? '-'}</td>
								<td class="mono secondary" style="font-size:13px">{t.phone ?? '-'}</td>
								<td class="secondary">{dateId(t.start_date)}</td>
								<td class="text-right">
									{#if t.outstanding > 0}
										<div class="mono" style="font-weight:500">{rupiah(t.outstanding)}</div>
										{#if t.overdue > 0}
											<StatusBadge status="overdue" label="{t.overdue} terlambat" />
										{/if}
									{:else}
										<span class="muted mono">Rp0</span>
									{/if}
								</td>
							</tr>
						{/each}
					</tbody>
				</table>
			</div>

			<div class="mobile-list">
				{#each items as t}
					<a href="/penyewa/{t.id}" class="mobile-row-card">
						<div class="mobile-row-top">
							<span style="font-weight:500">{t.name}</span>
							{#if t.room_number}<RoomTag number={t.room_number} />{/if}
						</div>
						<div class="mobile-row-meta">
							<span>{t.property_name ?? 'Belum ada kamar'}</span>
							<span class="mono">{rupiah(t.outstanding)}</span>
						</div>
					</a>
				{/each}
			</div>

			<Pagination {page} {perPage} {total} onpage={(p) => { page = p; load(); }} />
		{/if}
	</div>
</div>

<Modal open={addOpen} title="Tambah penyewa baru" subtitle="Penempatan kamar bisa dilakukan sekarang atau nanti" width="lg" onclose={() => (addOpen = false)}>
	<form id="add-tenant-form" onsubmit={submit} class="form-grid">
		<div class="field form-span-2">
			<label for="t-name">Nama lengkap</label>
			<input id="t-name" class="input" bind:value={form.name} placeholder="Nama sesuai KTP" required />
			{#if fields.name}<span class="field-error">{fields.name}</span>{/if}
		</div>
		<div class="field">
			<label for="t-phone">Nomor WhatsApp / HP</label>
			<input id="t-phone" class="input mono" bind:value={form.phone} placeholder="081234567890" />
			{#if fields.phone}<span class="field-error">{fields.phone}</span>{/if}
		</div>
		<div class="field">
			<label for="t-email">Email</label>
			<input id="t-email" type="email" class="input" bind:value={form.email} placeholder="nama@email.id" />
			{#if fields.email}<span class="field-error">{fields.email}</span>{/if}
		</div>
		<div class="field">
			<label for="t-occ">Pekerjaan / kampus</label>
			<input id="t-occ" class="input" bind:value={form.occupation} placeholder="Mahasiswa, karyawan, dsb" />
		</div>
		<div class="field">
			<label for="t-idn">Nomor KTP (opsional)</label>
			<input id="t-idn" class="input mono" bind:value={form.id_number} placeholder="3404..." />
		</div>
		<div class="field form-span-2">
			<label for="t-em">Kontak darurat</label>
			<input id="t-em" class="input" bind:value={form.emergency_contact} placeholder="Nama & nomor keluarga" />
		</div>
		<div class="field">
			<label for="t-room">Tempatkan ke kamar (opsional)</label>
			<select id="t-room" class="select" bind:value={form.assign_room_id}>
				<option value="">Nanti saja</option>
				{#each availRooms as r}
					<option value={String(r.id)}>{r.property_name} — Kamar {r.number} ({rupiah(r.monthly_rent)})</option>
				{/each}
			</select>
			{#if fields.room_id}<span class="field-error">{fields.room_id}</span>{/if}
		</div>
		<div class="field">
			<label for="t-start">Tanggal masuk</label>
			<input id="t-start" type="date" class="input" bind:value={form.start_date} disabled={!form.assign_room_id} />
		</div>
	</form>
	{#snippet footer()}
		<button type="button" class="btn btn-secondary" onclick={() => (addOpen = false)}>Batal</button>
		<button type="submit" form="add-tenant-form" class="btn btn-primary" disabled={busy}>
			{busy ? 'Menyimpan...' : 'Simpan penyewa'}
		</button>
	{/snippet}
</Modal>

<style>
	.row-link {
		font-weight: 500;
		color: var(--text);
	}
	.row-link:hover {
		color: var(--accent-ink);
		text-decoration: underline;
	}
</style>
