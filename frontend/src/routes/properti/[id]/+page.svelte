<script lang="ts">
	import { page } from '$app/stores';
	import { goto } from '$app/navigation';
	import { api, ApiError } from '$lib/api';
	import { auth } from '$lib/stores/auth.svelte';
	import { toast } from '$lib/stores/toast.svelte';
	import { rupiah, chargeModeLabel, currentPeriod, periodId } from '$lib/format';
	import Icon from '$lib/components/Icon.svelte';
	import StatusBadge from '$lib/components/StatusBadge.svelte';
	import RoomTag from '$lib/components/RoomTag.svelte';
	import Modal from '$lib/components/Modal.svelte';
	import ConfirmDialog from '$lib/components/ConfirmDialog.svelte';
	import Skeleton from '$lib/components/Skeleton.svelte';

	type Property = {
		id: number;
		name: string;
		address: string | null;
		city: string | null;
		notes: string | null;
		electricity_mode: string;
		electricity_rate: number;
		water_mode: string;
		water_rate: number;
		internet_fee: number;
		due_day: number;
		room_count: number;
		occupied: number;
		available: number;
		maintenance: number;
		monthly_rent_roll: number;
	};

	type Room = {
		id: number;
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

	type MeterSlot = {
		recorded: boolean;
		previous_reading: number;
		current_reading: number | null;
		usage: number | null;
		is_correction: boolean;
		correction_note: string | null;
	};

	type MeterRow = {
		room_id: number;
		room_number: string;
		floor: number;
		status: string;
		tenant_name: string | null;
		electricity: MeterSlot;
		water: MeterSlot;
	};

	const propId = $derived(Number($page.params.id));
	let prop = $state<Property | null>(null);
	let rooms = $state<Room[]>([]);
	let thisMonth = $state({ period: '', billed: 0, collected: 0 });
	let loading = $state(true);
	let tab = $state<'rooms' | 'meters'>('rooms');

	// Room modal
	let roomModal = $state(false);
	let editRoom = $state<Room | null>(null);
	let rForm = $state({ number: '', floor: 1, monthly_rent: 1200000, status: 'available', facilities: '', notes: '' });
	let rFields = $state<Record<string, string>>({});
	let rBusy = $state(false);

	// Confirm archive/delete
	let confirmArchive = $state(false);
	let confirmDelete = $state(false);
	let confirmBusy = $state(false);

	// Meters
	let meterPeriod = $state(currentPeriod());
	let meterRows = $state<MeterRow[]>([]);
	let meterDraft = $state<Record<string, { prev: number; curr: string; corr: boolean; note: string }>>({});
	let meterBusy = $state(false);

	async function load() {
		loading = true;
		try {
			const res = await api<{ property: Property; rooms: Room[]; this_month: typeof thisMonth }>(`/properties/${propId}`);
			prop = res.property;
			rooms = res.rooms;
			thisMonth = res.this_month;
		} catch (e: unknown) {
			toast.error(e instanceof Error ? e.message : 'Properti tidak ditemukan');
		} finally {
			loading = false;
		}
	}

	async function loadMeters() {
		try {
			const res = await api<{ rooms: MeterRow[] }>(`/properties/${propId}/meters?period=${meterPeriod}`);
			meterRows = res.rooms;
			const next: typeof meterDraft = {};
			for (const r of res.rooms) {
				next[`${r.room_id}:electricity`] = {
					prev: r.electricity.previous_reading,
					curr: r.electricity.current_reading !== null ? String(r.electricity.current_reading) : '',
					corr: r.electricity.is_correction,
					note: r.electricity.correction_note ?? ''
				};
				next[`${r.room_id}:water`] = {
					prev: r.water.previous_reading,
					curr: r.water.current_reading !== null ? String(r.water.current_reading) : '',
					corr: r.water.is_correction,
					note: r.water.correction_note ?? ''
				};
			}
			meterDraft = next;
		} catch (e: unknown) {
			toast.error(e instanceof Error ? e.message : 'Gagal memuat meteran');
		}
	}

	$effect(() => {
		if (propId) load();
	});

	$effect(() => {
		if (tab === 'meters' && propId && meterPeriod) loadMeters();
	});

	const floors = $derived.by(() => {
		const map = new Map<number, Room[]>();
		for (const r of rooms) {
			const list = map.get(r.floor) ?? [];
			list.push(r);
			map.set(r.floor, list);
		}
		return Array.from(map.entries()).sort((a, b) => a[0] - b[0]);
	});

	function openAddRoom() {
		editRoom = null;
		rFields = {};
		rForm = { number: '', floor: 1, monthly_rent: 1300000, status: 'available', facilities: 'AC, Kamar mandi dalam, WiFi', notes: '' };
		roomModal = true;
	}

	function openEditRoom(r: Room) {
		editRoom = r;
		rFields = {};
		rForm = {
			number: r.number,
			floor: r.floor,
			monthly_rent: r.monthly_rent,
			status: r.status === 'occupied' ? 'available' : r.status,
			facilities: r.facilities,
			notes: r.notes ?? ''
		};
		roomModal = true;
	}

	async function saveRoom(e: SubmitEvent) {
		e.preventDefault();
		rBusy = true;
		rFields = {};
		const body = {
			number: rForm.number,
			floor: Number(rForm.floor || 1),
			monthly_rent: Number(rForm.monthly_rent || 0),
			status: editRoom?.status === 'occupied' ? undefined : rForm.status,
			facilities: rForm.facilities,
			notes: rForm.notes
		};
		try {
			if (editRoom) {
				await api(`/rooms/${editRoom.id}`, { method: 'PUT', body });
				toast.ok(`Kamar ${rForm.number} diperbarui`);
			} else {
				await api(`/properties/${propId}/rooms`, { method: 'POST', body });
				toast.ok(`Kamar ${rForm.number} ditambahkan`);
			}
			roomModal = false;
			await load();
		} catch (err) {
			if (err instanceof ApiError) {
				rFields = err.fields;
				toast.error(err.message);
			}
		} finally {
			rBusy = false;
		}
	}

	async function saveMeters() {
		if (!prop) return;
		const readings: {
			room_id: number;
			kind: string;
			previous_reading: number;
			current_reading: number;
			is_correction: boolean;
			correction_note?: string;
		}[] = [];

		for (const r of meterRows) {
			for (const kind of ['electricity', 'water'] as const) {
				const mode = kind === 'electricity' ? prop.electricity_mode : prop.water_mode;
				if (mode !== 'metered') continue;
				const d = meterDraft[`${r.room_id}:${kind}`];
				if (!d || d.curr.trim() === '') continue;
				readings.push({
					room_id: r.room_id,
					kind,
					previous_reading: Number(d.prev || 0),
					current_reading: Number(d.curr),
					is_correction: d.corr,
					correction_note: d.note.trim() || undefined
				});
			}
		}
		if (readings.length === 0) {
			toast.error('Isi minimal satu angka meteran sekarang');
			return;
		}
		meterBusy = true;
		try {
			await api(`/properties/${propId}/meters`, {
				method: 'POST',
				body: { period: meterPeriod, readings }
			});
			toast.ok(`${readings.length} pembacaan meteran disimpan`);
			await loadMeters();
		} catch (err) {
			toast.error(err instanceof Error ? err.message : 'Gagal menyimpan meteran');
		} finally {
			meterBusy = false;
		}
	}

	async function doArchive() {
		confirmBusy = true;
		try {
			await api(`/properties/${propId}/archive`, { method: 'POST' });
			toast.ok('Properti diarsipkan');
			goto('/properti');
		} catch (err) {
			toast.error(err instanceof Error ? err.message : 'Gagal mengarsipkan');
		} finally {
			confirmBusy = false;
			confirmArchive = false;
		}
	}

	async function doDelete() {
		confirmBusy = true;
		try {
			await api(`/properties/${propId}`, { method: 'DELETE' });
			toast.ok('Properti dihapus');
			goto('/properti');
		} catch (err) {
			toast.error(err instanceof Error ? err.message : 'Gagal menghapus');
		} finally {
			confirmBusy = false;
			confirmDelete = false;
		}
	}
</script>

<svelte:head>
	<title>{prop?.name ?? 'Detail properti'} — Kosan</title>
</svelte:head>

<div class="enter">
	<a href="/properti" class="back-link">
		<Icon name="back" size={16} />
		<span>Semua properti</span>
	</a>

	{#if loading}
		<Skeleton height="120px" radius="14px" />
	{:else if prop}
		<div class="page-head" style="margin-top: var(--s-2)">
			<div>
				<h1>{prop.name}</h1>
				<p class="page-sub">{prop.address ?? ''}{prop.city ? `, ${prop.city}` : ''}</p>
			</div>
			<div class="page-actions">
				{#if auth.isOwner}
					<button type="button" class="btn btn-secondary" onclick={() => (confirmArchive = true)}>
						<Icon name="archive" size={16} />
						<span>Arsipkan</span>
					</button>
					<button type="button" class="btn btn-danger" onclick={() => (confirmDelete = true)}>
						<Icon name="trash" size={16} />
						<span>Hapus</span>
					</button>
				{/if}
				<button type="button" class="btn btn-primary" onclick={openAddRoom}>
					<Icon name="plus" size={16} />
					<span>Tambah kamar</span>
				</button>
			</div>
		</div>

		<!-- Summary strip -->
		<div class="summary-strip">
			<div class="sum-item card">
				<span class="muted">Kamar terisi</span>
				<strong class="num">{prop.occupied}/{prop.room_count}</strong>
			</div>
			<div class="sum-item card">
				<span class="muted">Terkumpul {periodId(thisMonth.period)}</span>
				<strong class="mono">{rupiah(thisMonth.collected)}</strong>
			</div>
			<div class="sum-item card">
				<span class="muted">Listrik</span>
				<strong>
					{chargeModeLabel(prop.electricity_mode)}
					{#if prop.electricity_mode !== 'included'}
						<span class="mono muted" style="font-weight:400"> {rupiah(prop.electricity_rate)}</span>
					{/if}
				</strong>
			</div>
			<div class="sum-item card">
				<span class="muted">Air · Jatuh tempo</span>
				<strong>{chargeModeLabel(prop.water_mode)} · Tgl {prop.due_day}</strong>
			</div>
		</div>

		<div class="tabs">
			<button type="button" class="tab" class:active={tab === 'rooms'} onclick={() => (tab = 'rooms')}>
				Denah kamar
				<span class="tab-count">{rooms.length}</span>
			</button>
			<button type="button" class="tab" class:active={tab === 'meters'} onclick={() => (tab = 'meters')}>
				Catat meteran
			</button>
		</div>

		{#if tab === 'rooms'}
			<div class="floors">
				{#each floors as [floor, list]}
					<section class="floor-group">
						<div class="floor-label">Lantai {floor}</div>
						<div class="room-matrix">
							{#each list as r}
								<div class="room-tile room-{r.status}">
									<div class="rt-top">
										<RoomTag number={r.number} status={r.status} />
										<button
											type="button"
											class="btn btn-ghost btn-icon btn-sm"
											onclick={() => openEditRoom(r)}
											aria-label="Ubah kamar {r.number}"
										>
											<Icon name="edit" size={14} />
										</button>
									</div>
									<div class="rt-tenant">
										{#if r.tenant_id && r.tenant_name}
											<a href="/penyewa/{r.tenant_id}" class="rt-name truncate">{r.tenant_name}</a>
										{:else}
											<span class="muted">{r.status === 'maintenance' ? 'Sedang perbaikan' : 'Kosong'}</span>
										{/if}
									</div>
									<div class="rt-foot">
										<span class="mono rt-rent">{rupiah(r.monthly_rent)}</span>
										<StatusBadge status={r.status} />
									</div>
									{#if r.open_balance > 0}
										<div class="rt-warn mono">Tunggakan {rupiah(r.open_balance)}</div>
									{/if}
								</div>
							{/each}
						</div>
					</section>
				{/each}
			</div>
		{:else}
			<div class="card-flush">
				<div class="meter-head">
					<div>
						<h2>Pembacaan meteran</h2>
						<p class="muted" style="font-size:12px">
							Angka sekarang tidak boleh lebih kecil dari angka sebelumnya kecuali ditandai sebagai koreksi
						</p>
					</div>
					<div class="toolbar-group">
						<input type="month" class="input" style="width:170px;height:34px" bind:value={meterPeriod} />
						{#if prop.electricity_mode === 'metered' || prop.water_mode === 'metered'}
							<button type="button" class="btn btn-primary btn-sm" onclick={saveMeters} disabled={meterBusy}>
								{meterBusy ? 'Menyimpan...' : 'Simpan meteran'}
							</button>
						{/if}
					</div>
				</div>

				{#if prop.electricity_mode !== 'metered' && prop.water_mode !== 'metered'}
					<div style="padding: var(--s-6)">
						<p class="secondary">
							Properti ini tidak menggunakan penagihan berbasis meteran. Listrik ({chargeModeLabel(prop.electricity_mode)}) dan air ({chargeModeLabel(prop.water_mode)}) dihitung otomatis saat tagihan dibuat.
						</p>
					</div>
				{:else}
					<div class="table-wrap">
						<table class="data">
							<thead>
								<tr>
									<th>Kamar</th>
									<th>Penyewa</th>
									<th>Jenis</th>
									<th class="text-right">Angka lalu</th>
									<th class="text-right">Angka sekarang</th>
									<th class="text-right">Pakai</th>
									<th>Koreksi</th>
								</tr>
							</thead>
							<tbody>
								{#each meterRows as r}
									{#each (['electricity', 'water'] as const).filter((k) => (k === 'electricity' ? prop?.electricity_mode : prop?.water_mode) === 'metered') as kind}
										{@const key = `${r.room_id}:${kind}`}
										{@const d = meterDraft[key]}
										{#if d}
											{@const currNum = d.curr.trim() !== '' ? Number(d.curr) : null}
											{@const usage = currNum !== null ? currNum - Number(d.prev || 0) : null}
											{@const unit = kind === 'electricity' ? 'kWh' : 'm³'}
											<tr>
												<td><RoomTag number={r.room_number} status={r.status} /></td>
												<td>{r.tenant_name ?? '-'}</td>
												<td>
													<span class="kind-pill">
														<Icon name={kind === 'electricity' ? 'bolt' : 'water'} size={14} />
														{kind === 'electricity' ? 'Listrik' : 'Air'}
													</span>
												</td>
												<td class="text-right">
													<input type="number" min="0" class="input mono m-input" bind:value={d.prev} />
												</td>
												<td class="text-right">
													<input
														type="number"
														min="0"
														class="input mono m-input"
														bind:value={d.curr}
														placeholder="Angka baru"
														aria-invalid={usage !== null && usage < 0 && !d.corr ? 'true' : undefined}
													/>
												</td>
												<td class="text-right mono {usage !== null && usage < 0 ? 'bad' : ''}">
													{usage !== null ? `${usage} ${unit}` : '-'}
												</td>
												<td>
													<label class="corr-check">
														<input type="checkbox" bind:checked={d.corr} />
														<span>Koreksi</span>
													</label>
													{#if d.corr}
														<input
															class="input"
															style="height:30px;margin-top:4px;min-width:140px;font-size:12px"
															bind:value={d.note}
															placeholder="Alasan koreksi"
														/>
													{/if}
												</td>
											</tr>
										{/if}
									{/each}
								{/each}
							</tbody>
						</table>
					</div>
				{/if}
			</div>
		{/if}
	{/if}
</div>

<Modal
	open={roomModal}
	title={editRoom ? `Ubah kamar ${editRoom.number}` : 'Tambah kamar'}
	onclose={() => (roomModal = false)}
>
	<form id="room-form" onsubmit={saveRoom} class="form-grid">
		<div class="field">
			<label for="r-num">Nomor kamar</label>
			<input id="r-num" class="input mono" bind:value={rForm.number} placeholder="A5" required />
			{#if rFields.number}<span class="field-error">{rFields.number}</span>{/if}
		</div>
		<div class="field">
			<label for="r-floor">Lantai</label>
			<input id="r-floor" type="number" min="1" class="input mono" bind:value={rForm.floor} />
		</div>
		<div class="field">
			<label for="r-rent">Harga sewa / bulan (Rp)</label>
			<input id="r-rent" type="number" min="0" class="input mono" bind:value={rForm.monthly_rent} required />
			{#if rFields.monthly_rent}<span class="field-error">{rFields.monthly_rent}</span>{/if}
		</div>
		<div class="field">
			<label for="r-status">Status</label>
			<select id="r-status" class="select" bind:value={rForm.status} disabled={editRoom?.status === 'occupied'}>
				<option value="available">Tersedia</option>
				<option value="maintenance">Perbaikan</option>
			</select>
			{#if editRoom?.status === 'occupied'}
				<span class="field-hint">Diubah lewat keluar penyewa</span>
			{/if}
		</div>
		<div class="field form-span-2">
			<label for="r-fac">Fasilitas (pisahkan dengan koma)</label>
			<input id="r-fac" class="input" bind:value={rForm.facilities} placeholder="AC, Kamar mandi dalam, WiFi" />
		</div>
		<div class="field form-span-2">
			<label for="r-notes">Catatan</label>
			<textarea id="r-notes" class="textarea" rows="2" bind:value={rForm.notes}></textarea>
		</div>
	</form>
	{#snippet footer()}
		<button type="button" class="btn btn-secondary" onclick={() => (roomModal = false)}>Batal</button>
		<button type="submit" form="room-form" class="btn btn-primary" disabled={rBusy}>
			{rBusy ? 'Menyimpan...' : 'Simpan'}
		</button>
	{/snippet}
</Modal>

<ConfirmDialog
	open={confirmArchive}
	title="Arsipkan properti"
	message="Properti yang diarsipkan akan disembunyikan dari daftar aktif namun riwayat tagihannya tetap tersimpan."
	confirmLabel="Arsipkan"
	busy={confirmBusy}
	onconfirm={doArchive}
	onclose={() => (confirmArchive = false)}
/>

<ConfirmDialog
	open={confirmDelete}
	title="Hapus properti permanen"
	message="Hanya properti tanpa riwayat sewa atau tagihan yang bisa dihapus permanen. Lanjutkan?"
	confirmLabel="Hapus permanen"
	danger
	busy={confirmBusy}
	onconfirm={doDelete}
	onclose={() => (confirmDelete = false)}
/>

<style>
	.back-link {
		display: inline-flex;
		align-items: center;
		gap: 6px;
		font-size: 13px;
		color: var(--text-secondary);
		margin-bottom: var(--s-2);
	}
	.back-link:hover {
		color: var(--text);
	}
	.summary-strip {
		display: grid;
		grid-template-columns: repeat(4, minmax(0, 1fr));
		gap: var(--s-3);
		margin-bottom: var(--s-5);
	}
	.sum-item {
		padding: var(--s-4);
		display: flex;
		flex-direction: column;
		gap: 4px;
		font-size: 13px;
	}
	.sum-item strong {
		font-size: 16px;
		font-weight: 500;
	}
	.floors {
		display: flex;
		flex-direction: column;
		gap: var(--s-6);
	}
	.floor-label {
		font-size: 13px;
		font-weight: 500;
		color: var(--text-secondary);
		margin-bottom: var(--s-3);
	}
	.room-matrix {
		display: grid;
		grid-template-columns: repeat(auto-fill, minmax(220px, 1fr));
		gap: var(--s-3);
	}
	.room-tile {
		display: flex;
		flex-direction: column;
		gap: var(--s-3);
		padding: var(--s-4);
		background: var(--surface-raised);
		border: 1px solid var(--border);
		border-radius: var(--r-lg);
		box-shadow: var(--shadow-sm);
		transition: border-color var(--dur-fast) var(--ease);
	}
	.room-tile:hover {
		border-color: var(--border-strong);
	}
	.room-available {
		border-left: 3px solid var(--paid);
	}
	.room-occupied {
		border-left: 3px solid var(--accent);
	}
	.room-maintenance {
		border-left: 3px solid var(--pending);
	}
	.rt-top {
		display: flex;
		align-items: center;
		justify-content: space-between;
	}
	.rt-tenant {
		font-size: 14px;
		min-height: 21px;
	}
	.rt-name {
		font-weight: 500;
		display: block;
	}
	.rt-name:hover {
		color: var(--accent-ink);
	}
	.rt-foot {
		display: flex;
		align-items: center;
		justify-content: space-between;
		gap: var(--s-2);
	}
	.rt-rent {
		font-size: 13px;
		color: var(--text-secondary);
	}
	.rt-warn {
		font-size: 11px;
		color: var(--overdue);
		background: var(--overdue-soft);
		padding: 4px 8px;
		border-radius: 6px;
	}

	.meter-head {
		display: flex;
		align-items: center;
		justify-content: space-between;
		gap: var(--s-4);
		flex-wrap: wrap;
		padding: var(--s-4) var(--s-5);
		border-bottom: 1px solid var(--border);
	}
	.m-input {
		width: 128px;
		height: 32px;
		text-align: right;
	}
	.kind-pill {
		display: inline-flex;
		align-items: center;
		gap: 5px;
		font-size: 13px;
		color: var(--text-secondary);
	}
	.corr-check {
		display: inline-flex;
		align-items: center;
		gap: 6px;
		font-size: 12px;
		color: var(--text-secondary);
		cursor: pointer;
	}
	.bad {
		color: var(--overdue);
		font-weight: 500;
	}
	@media (max-width: 900px) {
		.summary-strip {
			grid-template-columns: repeat(2, 1fr);
		}
	}
</style>
