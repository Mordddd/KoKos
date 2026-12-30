<script lang="ts">
	import { onMount } from 'svelte';
	import { api, qs, ApiError } from '$lib/api';
	import { toast } from '$lib/stores/toast.svelte';
	import { rupiah } from '$lib/format';
	import Icon from '$lib/components/Icon.svelte';
	import StatusBadge from '$lib/components/StatusBadge.svelte';
	import RoomTag from '$lib/components/RoomTag.svelte';
	import Modal from '$lib/components/Modal.svelte';
	import EmptyState from '$lib/components/EmptyState.svelte';
	import Skeleton from '$lib/components/Skeleton.svelte';

	type Property = { id: number; name: string };
	type Room = {
		id: number;
		property_id: number;
		property_name: string;
		number: string;
		floor: number;
		monthly_rent: number;
		status: string;
		facilities: string;
		notes: string | null;
		tenant_id: number | null;
		tenant_name: string | null;
		open_balance: number;
	};

	let properties = $state<Property[]>([]);
	let rooms = $state<Room[]>([]);
	let loading = $state(true);
	let view = $state<'grid' | 'table'>('grid');
	let filterProp = $state('');
	let filterStatus = $state('');
	let filterQ = $state('');

	let roomModal = $state(false);
	let editRoom = $state<Room | null>(null);
	let busy = $state(false);
	let fields = $state<Record<string, string>>({});
	let form = $state({ property_id: '', number: '', floor: 1, monthly_rent: 1300000, status: 'available', facilities: '', notes: '' });

	async function loadProps() {
		properties = await api<Property[]>('/properties');
		if (!form.property_id && properties.length) form.property_id = String(properties[0].id);
	}

	async function loadRooms() {
		loading = true;
		try {
			rooms = await api<Room[]>(
				'/rooms' + qs({ property_id: filterProp, status: filterStatus, q: filterQ })
			);
		} catch (e: unknown) {
			toast.error(e instanceof Error ? e.message : 'Gagal memuat kamar');
		} finally {
			loading = false;
		}
	}

	onMount(async () => {
		await loadProps();
		await loadRooms();
	});

	function openAdd() {
		editRoom = null;
		fields = {};
		form = {
			property_id: filterProp || String(properties[0]?.id ?? ''),
			number: '',
			floor: 1,
			monthly_rent: 1300000,
			status: 'available',
			facilities: 'AC, Kamar mandi dalam, WiFi',
			notes: ''
		};
		roomModal = true;
	}

	function openEdit(r: Room) {
		editRoom = r;
		fields = {};
		form = {
			property_id: String(r.property_id),
			number: r.number,
			floor: r.floor,
			monthly_rent: r.monthly_rent,
			status: r.status === 'occupied' ? 'available' : r.status,
			facilities: r.facilities,
			notes: r.notes ?? ''
		};
		roomModal = true;
	}

	async function save(e: SubmitEvent) {
		e.preventDefault();
		busy = true;
		fields = {};
		const body = {
			number: form.number,
			floor: Number(form.floor || 1),
			monthly_rent: Number(form.monthly_rent || 0),
			status: editRoom?.status === 'occupied' ? undefined : form.status,
			facilities: form.facilities,
			notes: form.notes
		};
		try {
			if (editRoom) {
				await api(`/rooms/${editRoom.id}`, { method: 'PUT', body });
				toast.ok('Kamar diperbarui');
			} else {
				await api(`/properties/${form.property_id}/rooms`, { method: 'POST', body });
				toast.ok('Kamar ditambahkan');
			}
			roomModal = false;
			await loadRooms();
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
	<title>Kamar — Kosan</title>
</svelte:head>

<div class="enter">
	<div class="page-head">
		<div>
			<h1>Kamar</h1>
			<p class="page-sub">Pantau ketersediaan, harga sewa, fasilitas, dan penyewa tiap kamar</p>
		</div>
		<div class="page-actions">
			<div class="view-switch">
				<button type="button" class="vs-btn" class:active={view === 'grid'} onclick={() => (view = 'grid')} aria-label="Tampilan kartu">
					<Icon name="grid" size={16} />
				</button>
				<button type="button" class="vs-btn" class:active={view === 'table'} onclick={() => (view = 'table')} aria-label="Tampilan tabel">
					<Icon name="list" size={16} />
				</button>
			</div>
			<button type="button" class="btn btn-primary" onclick={openAdd} disabled={properties.length === 0}>
				<Icon name="plus" size={16} />
				<span>Tambah kamar</span>
			</button>
		</div>
	</div>

	<div class="toolbar">
		<div class="toolbar-group">
			<div class="search-box">
				<span class="search-ico"><Icon name="search" size={16} /></span>
				<input class="input" placeholder="Cari nomor atau penyewa" bind:value={filterQ} oninput={loadRooms} />
			</div>
			<select class="select" style="width:200px;height:36px" bind:value={filterProp} onchange={loadRooms}>
				<option value="">Semua properti</option>
				{#each properties as pr}
					<option value={String(pr.id)}>{pr.name}</option>
				{/each}
			</select>
			<select class="select" style="width:160px;height:36px" bind:value={filterStatus} onchange={loadRooms}>
				<option value="">Semua status</option>
				<option value="available">Tersedia</option>
				<option value="occupied">Terisi</option>
				<option value="maintenance">Perbaikan</option>
			</select>
		</div>
		<span class="muted mono" style="font-size:12px">{rooms.length} kamar</span>
	</div>

	{#if loading}
		<Skeleton height="260px" radius="14px" />
	{:else if rooms.length === 0}
		<div class="card">
			<EmptyState icon="bed" title="Tidak ada kamar ditemukan" description="Ubah filter atau tambahkan kamar baru." />
		</div>
	{:else if view === 'grid'}
		<div class="room-grid">
			{#each rooms as r}
				<div class="card r-card">
					<div class="rc-head">
						<div style="display:flex;align-items:center;gap:8px">
							<RoomTag number={r.number} status={r.status} />
							<span class="muted" style="font-size:12px">Lt. {r.floor}</span>
						</div>
						<button type="button" class="btn btn-ghost btn-icon btn-sm" onclick={() => openEdit(r)} aria-label="Ubah kamar">
							<Icon name="edit" size={15} />
						</button>
					</div>
					<div class="rc-prop">{r.property_name}</div>
					<div class="rc-tenant">
						{#if r.tenant_id && r.tenant_name}
							<a href="/penyewa/{r.tenant_id}" class="rc-name">{r.tenant_name}</a>
						{:else}
							<span class="muted">{r.status === 'maintenance' ? 'Dalam perbaikan' : 'Siap dihuni'}</span>
						{/if}
					</div>
					{#if r.facilities}
						<div class="rc-fac truncate muted">{r.facilities}</div>
					{/if}
					<div class="rc-foot">
						<span class="mono" style="font-weight:500">{rupiah(r.monthly_rent)}</span>
						<StatusBadge status={r.status} />
					</div>
				</div>
			{/each}
		</div>
	{:else}
		<div class="card-flush">
			<div class="table-wrap desktop-table">
				<table class="data">
					<thead>
						<tr>
							<th>Kamar</th>
							<th>Properti</th>
							<th>Lantai</th>
							<th>Penyewa</th>
							<th>Fasilitas</th>
							<th class="text-right">Sewa / bulan</th>
							<th>Status</th>
							<th class="text-right">Aksi</th>
						</tr>
					</thead>
					<tbody>
						{#each rooms as r}
							<tr>
								<td><RoomTag number={r.number} status={r.status} /></td>
								<td><a href="/properti/{r.property_id}">{r.property_name}</a></td>
								<td class="mono muted">{r.floor}</td>
								<td>
									{#if r.tenant_id && r.tenant_name}
										<a href="/penyewa/{r.tenant_id}" style="font-weight:500">{r.tenant_name}</a>
									{:else}
										<span class="muted">-</span>
									{/if}
								</td>
								<td class="muted" style="max-width:240px"><div class="truncate">{r.facilities || '-'}</div></td>
								<td class="text-right mono">{rupiah(r.monthly_rent)}</td>
								<td><StatusBadge status={r.status} /></td>
								<td class="text-right">
									<button type="button" class="btn btn-ghost btn-sm" onclick={() => openEdit(r)}>Ubah</button>
								</td>
							</tr>
						{/each}
					</tbody>
				</table>
			</div>
			<div class="mobile-list">
				{#each rooms as r}
					<div class="mobile-row-card">
						<div class="mobile-row-top">
							<RoomTag number={r.number} status={r.status} />
							<StatusBadge status={r.status} />
						</div>
						<div class="mobile-row-meta">
							<span>{r.tenant_name ?? r.property_name}</span>
							<span class="mono">{rupiah(r.monthly_rent)}</span>
						</div>
					</div>
				{/each}
			</div>
		</div>
	{/if}
</div>

<Modal open={roomModal} title={editRoom ? `Ubah kamar ${editRoom.number}` : 'Tambah kamar'} onclose={() => (roomModal = false)}>
	<form id="rooms-form" onsubmit={save} class="form-grid">
		{#if !editRoom}
			<div class="field form-span-2">
				<label for="rf-prop">Properti</label>
				<select id="rf-prop" class="select" bind:value={form.property_id} required>
					{#each properties as pr}
						<option value={String(pr.id)}>{pr.name}</option>
					{/each}
				</select>
			</div>
		{/if}
		<div class="field">
			<label for="rf-num">Nomor kamar</label>
			<input id="rf-num" class="input mono" bind:value={form.number} placeholder="A5" required />
			{#if fields.number}<span class="field-error">{fields.number}</span>{/if}
		</div>
		<div class="field">
			<label for="rf-floor">Lantai</label>
			<input id="rf-floor" type="number" min="1" class="input mono" bind:value={form.floor} />
		</div>
		<div class="field">
			<label for="rf-rent">Sewa bulanan (Rp)</label>
			<input id="rf-rent" type="number" min="0" class="input mono" bind:value={form.monthly_rent} required />
		</div>
		<div class="field">
			<label for="rf-status">Status</label>
			<select id="rf-status" class="select" bind:value={form.status} disabled={editRoom?.status === 'occupied'}>
				<option value="available">Tersedia</option>
				<option value="maintenance">Perbaikan</option>
			</select>
		</div>
		<div class="field form-span-2">
			<label for="rf-fac">Fasilitas</label>
			<input id="rf-fac" class="input" bind:value={form.facilities} placeholder="AC, Kamar mandi dalam, WiFi" />
		</div>
	</form>
	{#snippet footer()}
		<button type="button" class="btn btn-secondary" onclick={() => (roomModal = false)}>Batal</button>
		<button type="submit" form="rooms-form" class="btn btn-primary" disabled={busy}>
			{busy ? 'Menyimpan...' : 'Simpan'}
		</button>
	{/snippet}
</Modal>

<style>
	.view-switch {
		display: inline-flex;
		padding: 3px;
		background: var(--bg-subtle);
		border: 1px solid var(--border);
		border-radius: var(--r-md);
		gap: 2px;
	}
	.vs-btn {
		width: 30px;
		height: 28px;
		border: 0;
		background: transparent;
		color: var(--text-muted);
		border-radius: 7px;
		display: flex;
		align-items: center;
		justify-content: center;
	}
	.vs-btn.active {
		background: var(--surface-raised);
		color: var(--text);
		box-shadow: var(--shadow-sm);
	}
	.room-grid {
		display: grid;
		grid-template-columns: repeat(auto-fill, minmax(240px, 1fr));
		gap: var(--s-4);
	}
	.r-card {
		display: flex;
		flex-direction: column;
		gap: var(--s-2);
		padding: var(--s-4);
	}
	.rc-head {
		display: flex;
		align-items: center;
		justify-content: space-between;
	}
	.rc-prop {
		font-size: 12px;
		color: var(--text-muted);
	}
	.rc-tenant {
		font-size: 14px;
		margin-top: 2px;
	}
	.rc-name {
		font-weight: 500;
	}
	.rc-name:hover {
		color: var(--accent-ink);
	}
	.rc-fac {
		font-size: 12px;
	}
	.rc-foot {
		display: flex;
		align-items: center;
		justify-content: space-between;
		padding-top: var(--s-3);
		margin-top: var(--s-2);
		border-top: 1px solid var(--border);
		font-size: 13px;
	}
</style>
