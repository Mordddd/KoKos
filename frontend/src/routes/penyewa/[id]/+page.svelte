<script lang="ts">
	import { page } from '$app/stores';
	import { goto } from '$app/navigation';
	import { api, ApiError } from '$lib/api';
	import { auth } from '$lib/stores/auth.svelte';
	import { toast } from '$lib/stores/toast.svelte';
	import { rupiah, dateId, periodId, methodLabel, todayIso } from '$lib/format';
	import Icon from '$lib/components/Icon.svelte';
	import RoomTag from '$lib/components/RoomTag.svelte';
	import StatusBadge from '$lib/components/StatusBadge.svelte';
	import Modal from '$lib/components/Modal.svelte';
	import ConfirmDialog from '$lib/components/ConfirmDialog.svelte';
	import Skeleton from '$lib/components/Skeleton.svelte';

	type TenantDetail = {
		tenant: {
			id: number;
			name: string;
			phone: string | null;
			email: string | null;
			id_number: string | null;
			occupation: string | null;
			emergency_contact: string | null;
			notes: string | null;
			archived_at: string | null;
		};
		assignments: {
			id: number;
			room_id: number;
			room_number: string;
			property_id: number;
			property_name: string;
			start_date: string;
			end_date: string | null;
			rent_amount: number;
			active: number;
		}[];
		invoices: {
			id: number;
			number: string;
			period: string;
			due_date: string;
			total: number;
			paid: number;
			state: string;
		}[];
		payments: {
			id: number;
			receipt_number: string;
			invoice_id: number;
			invoice_number: string;
			period: string;
			amount: number;
			paid_at: string;
			method: string;
			voided_at: string | null;
		}[];
		summary: { billed: number; paid: number; outstanding: number; overdue_count: number };
		account: { id: number; email: string; active: boolean; last_login_at: string | null } | null;
	};

	const tid = $derived(Number($page.params.id));
	let data = $state<TenantDetail | null>(null);
	let loading = $state(true);
	let availRooms = $state<{ id: number; number: string; property_name: string; monthly_rent: number }[]>([]);

	let editOpen = $state(false);
	let assignOpen = $state(false);
	let checkoutOpen = $state(false);
	let accountOpen = $state(false);
	let archiveOpen = $state(false);
	let busy = $state(false);

	let editForm = $state({ name: '', phone: '', email: '', id_number: '', occupation: '', emergency_contact: '', notes: '' });
	let assignForm = $state({ room_id: '', start_date: todayIso(), rent_amount: '' });
	let checkoutDate = $state(todayIso());
	let accForm = $state({ email: '', password: '' });

	async function load() {
		loading = true;
		try {
			data = await api<TenantDetail>(`/tenants/${tid}`);
		} catch (e: unknown) {
			toast.error(e instanceof Error ? e.message : 'Penyewa tidak ditemukan');
		} finally {
			loading = false;
		}
	}

	$effect(() => {
		if (tid) load();
	});

	const activeAssign = $derived(data?.assignments.find((a) => a.active === 1) ?? null);

	function openEdit() {
		if (!data) return;
		const t = data.tenant;
		editForm = {
			name: t.name,
			phone: t.phone ?? '',
			email: t.email ?? '',
			id_number: t.id_number ?? '',
			occupation: t.occupation ?? '',
			emergency_contact: t.emergency_contact ?? '',
			notes: t.notes ?? ''
		};
		editOpen = true;
	}

	async function openAssign() {
		availRooms = await api('/rooms?status=available');
		assignForm = { room_id: availRooms[0] ? String(availRooms[0].id) : '', start_date: todayIso(), rent_amount: '' };
		assignOpen = true;
	}

	function openAccount() {
		accForm = { email: data?.account?.email ?? data?.tenant.email ?? '', password: '' };
		accountOpen = true;
	}

	async function saveEdit(e: SubmitEvent) {
		e.preventDefault();
		busy = true;
		try {
			await api(`/tenants/${tid}`, { method: 'PUT', body: editForm });
			toast.ok('Profil penyewa diperbarui');
			editOpen = false;
			await load();
		} catch (err) {
			toast.error(err instanceof Error ? err.message : 'Gagal menyimpan');
		} finally {
			busy = false;
		}
	}

	async function submitAssign(e: SubmitEvent) {
		e.preventDefault();
		busy = true;
		try {
			await api(`/tenants/${tid}/assign`, {
				method: 'POST',
				body: {
					room_id: Number(assignForm.room_id),
					start_date: assignForm.start_date,
					rent_amount: assignForm.rent_amount ? Number(assignForm.rent_amount) : undefined
				}
			});
			toast.ok('Penyewa berhasil ditempatkan di kamar');
			assignOpen = false;
			await load();
		} catch (err) {
			toast.error(err instanceof Error ? err.message : 'Gagal menempatkan kamar');
		} finally {
			busy = false;
		}
	}

	async function submitCheckout(e: SubmitEvent) {
		e.preventDefault();
		busy = true;
		try {
			await api(`/tenants/${tid}/checkout`, { method: 'POST', body: { end_date: checkoutDate } });
			toast.ok('Tanggal keluar dicatat dan kamar kembali tersedia');
			checkoutOpen = false;
			await load();
		} catch (err) {
			toast.error(err instanceof Error ? err.message : 'Gagal mencatat keluar');
		} finally {
			busy = false;
		}
	}

	async function submitAccount(e: SubmitEvent) {
		e.preventDefault();
		busy = true;
		try {
			await api(`/tenants/${tid}/account`, { method: 'POST', body: accForm });
			toast.ok('Akun portal penyewa disimpan');
			accountOpen = false;
			await load();
		} catch (err) {
			toast.error(err instanceof ApiError ? err.message : 'Gagal mengatur akun');
		} finally {
			busy = false;
		}
	}

	async function doArchive() {
		busy = true;
		try {
			await api(`/tenants/${tid}/archive`, { method: 'POST' });
			toast.ok('Penyewa diarsipkan');
			goto('/penyewa');
		} catch (err) {
			toast.error(err instanceof Error ? err.message : 'Gagal mengarsipkan');
		} finally {
			busy = false;
			archiveOpen = false;
		}
	}
</script>

<svelte:head>
	<title>{data?.tenant.name ?? 'Detail penyewa'} — Kosan</title>
</svelte:head>

<div class="enter">
	<a href="/penyewa" class="back-link">
		<Icon name="back" size={16} />
		<span>Semua penyewa</span>
	</a>

	{#if loading}
		<Skeleton height="160px" radius="14px" />
	{:else if data}
		<div class="page-head" style="margin-top: var(--s-2)">
			<div>
				<h1>{data.tenant.name}</h1>
				<p class="page-sub">
					{#if activeAssign}
						{activeAssign.property_name} · Kamar {activeAssign.room_number} · Masuk {dateId(activeAssign.start_date)}
					{:else}
						Tidak sedang menempati kamar
					{/if}
				</p>
			</div>
			<div class="page-actions">
				<button type="button" class="btn btn-secondary" onclick={openEdit}>
					<Icon name="edit" size={16} />
					<span>Ubah profil</span>
				</button>
				{#if activeAssign}
					<button type="button" class="btn btn-secondary" onclick={() => (checkoutOpen = true)}>
						Catat keluar
					</button>
				{:else if !data.tenant.archived_at}
					<button type="button" class="btn btn-primary" onclick={openAssign}>
						Tempatkan ke kamar
					</button>
				{/if}
				{#if auth.isOwner && !data.tenant.archived_at && !activeAssign}
					<button type="button" class="btn btn-danger" onclick={() => (archiveOpen = true)}>
						Arsipkan
					</button>
				{/if}
			</div>
		</div>

		<div class="kpi-row">
			<div class="card kpi"><span class="muted">Total ditagih</span><strong class="mono">{rupiah(data.summary.billed)}</strong></div>
			<div class="card kpi"><span class="muted">Sudah dibayar</span><strong class="mono tone-ok">{rupiah(data.summary.paid)}</strong></div>
			<div class="card kpi"><span class="muted">Sisa tagihan</span><strong class="mono">{rupiah(data.summary.outstanding)}</strong></div>
			<div class="card kpi"><span class="muted">Terlambat</span><strong class="num">{data.summary.overdue_count} tagihan</strong></div>
		</div>

		<div class="detail-grid">
			<div class="col">
				<section class="card">
					<div class="sec-head">
						<h2>Informasi penyewa</h2>
					</div>
					<dl class="kv">
						<dt>Telepon</dt><dd class="mono">{data.tenant.phone ?? '-'}</dd>
						<dt>Email</dt><dd>{data.tenant.email ?? '-'}</dd>
						<dt>Pekerjaan</dt><dd>{data.tenant.occupation ?? '-'}</dd>
						<dt>No. KTP</dt><dd class="mono">{data.tenant.id_number ?? '-'}</dd>
						<dt>Kontak darurat</dt><dd>{data.tenant.emergency_contact ?? '-'}</dd>
						<dt>Catatan</dt><dd>{data.tenant.notes ?? '-'}</dd>
					</dl>
				</section>

				<section class="card">
					<div class="sec-head">
						<h2>Akses portal penyewa</h2>
						{#if !data.tenant.archived_at}
							<button type="button" class="btn btn-secondary btn-sm" onclick={openAccount}>
								{data.account ? 'Atur ulang' : 'Buat akun'}
							</button>
						{/if}
					</div>
					{#if data.account}
						<p class="secondary" style="font-size:13px">
							Email masuk: <span class="mono">{data.account.email}</span>
						</p>
						<p class="muted" style="font-size:12px;margin-top:4px">
							Status: {data.account.active ? 'Aktif' : 'Nonaktif'}
						</p>
					{:else}
						<p class="muted" style="font-size:13px">
							Belum punya akun portal. Buat akun agar penyewa bisa melihat tagihan dan mengunggah bukti transfer sendiri.
						</p>
					{/if}
				</section>

				<section class="card">
					<div class="sec-head"><h2>Riwayat kamar</h2></div>
					{#if data.assignments.length === 0}
						<p class="muted" style="font-size:13px">Belum ada riwayat penempatan kamar.</p>
					{:else}
						<div class="hist-list">
							{#each data.assignments as a}
								<div class="hist-row">
									<RoomTag number={a.room_number} status={a.active ? 'occupied' : undefined} />
									<div style="flex:1;min-width:0">
										<div style="font-size:13px;font-weight:500">{a.property_name}</div>
										<div class="muted" style="font-size:12px">
											{dateId(a.start_date)} — {a.end_date ? dateId(a.end_date) : 'Sekarang'}
										</div>
									</div>
									<span class="mono" style="font-size:13px">{rupiah(a.rent_amount)}</span>
								</div>
							{/each}
						</div>
					{/if}
				</section>
			</div>

			<div class="col">
				<section class="card-flush">
					<div class="panel-head"><h2>Riwayat tagihan</h2></div>
					{#if data.invoices.length === 0}
						<p class="muted" style="padding: var(--s-5);font-size:13px">Belum ada tagihan untuk penyewa ini.</p>
					{:else}
						<div class="table-wrap">
							<table class="data">
								<thead>
									<tr>
										<th>Tagihan</th>
										<th>Periode</th>
										<th class="text-right">Total</th>
										<th>Status</th>
									</tr>
								</thead>
								<tbody>
									{#each data.invoices as inv}
										<tr>
											<td><a href="/tagihan/{inv.id}" class="mono row-link">{inv.number}</a></td>
											<td>{periodId(inv.period)}</td>
											<td class="text-right mono">{rupiah(inv.total)}</td>
											<td><StatusBadge status={inv.state} /></td>
										</tr>
									{/each}
								</tbody>
							</table>
						</div>
					{/if}
				</section>

				<section class="card-flush">
					<div class="panel-head"><h2>Riwayat pembayaran</h2></div>
					{#if data.payments.length === 0}
						<p class="muted" style="padding: var(--s-5);font-size:13px">Belum ada pembayaran tercatat.</p>
					{:else}
						<div class="table-wrap">
							<table class="data">
								<thead>
									<tr>
										<th>Kuitansi</th>
										<th>Tanggal</th>
										<th>Metode</th>
										<th class="text-right">Nominal</th>
									</tr>
								</thead>
								<tbody>
									{#each data.payments as p}
										<tr style={p.voided_at ? 'opacity:0.55;text-decoration:line-through' : ''}>
											<td><a href="/pembayaran/{p.id}" class="mono row-link">{p.receipt_number}</a></td>
											<td>{dateId(p.paid_at)}</td>
											<td>{methodLabel(p.method)}</td>
											<td class="text-right mono">{rupiah(p.amount)}</td>
										</tr>
									{/each}
								</tbody>
							</table>
						</div>
					{/if}
				</section>
			</div>
		</div>
	{/if}
</div>

<Modal open={editOpen} title="Ubah profil penyewa" onclose={() => (editOpen = false)}>
	<form id="edit-t-form" onsubmit={saveEdit} class="form-grid">
		<div class="field form-span-2"><label for="et-name">Nama</label><input id="et-name" class="input" bind:value={editForm.name} required /></div>
		<div class="field"><label for="et-phone">Telepon</label><input id="et-phone" class="input mono" bind:value={editForm.phone} /></div>
		<div class="field"><label for="et-email">Email</label><input id="et-email" type="email" class="input" bind:value={editForm.email} /></div>
		<div class="field"><label for="et-occ">Pekerjaan</label><input id="et-occ" class="input" bind:value={editForm.occupation} /></div>
		<div class="field"><label for="et-idn">No. KTP</label><input id="et-idn" class="input mono" bind:value={editForm.id_number} /></div>
		<div class="field form-span-2"><label for="et-em">Kontak darurat</label><input id="et-em" class="input" bind:value={editForm.emergency_contact} /></div>
		<div class="field form-span-2"><label for="et-note">Catatan</label><textarea id="et-note" class="textarea" rows="2" bind:value={editForm.notes}></textarea></div>
	</form>
	{#snippet footer()}
		<button type="button" class="btn btn-secondary" onclick={() => (editOpen = false)}>Batal</button>
		<button type="submit" form="edit-t-form" class="btn btn-primary" disabled={busy}>Simpan</button>
	{/snippet}
</Modal>

<Modal open={assignOpen} title="Tempatkan ke kamar" onclose={() => (assignOpen = false)}>
	<form id="assign-form" onsubmit={submitAssign} class="form-grid">
		<div class="field form-span-2">
			<label for="as-room">Pilih kamar tersedia</label>
			<select id="as-room" class="select" bind:value={assignForm.room_id} required>
				{#each availRooms as r}
					<option value={String(r.id)}>{r.property_name} — {r.number} ({rupiah(r.monthly_rent)})</option>
				{/each}
			</select>
		</div>
		<div class="field">
			<label for="as-start">Tanggal masuk</label>
			<input id="as-start" type="date" class="input" bind:value={assignForm.start_date} required />
		</div>
		<div class="field">
			<label for="as-rent">Harga sewa khusus (opsional)</label>
			<input id="as-rent" type="number" min="0" class="input mono" bind:value={assignForm.rent_amount} placeholder="Sesuai harga kamar" />
		</div>
	</form>
	{#snippet footer()}
		<button type="button" class="btn btn-secondary" onclick={() => (assignOpen = false)}>Batal</button>
		<button type="submit" form="assign-form" class="btn btn-primary" disabled={busy || availRooms.length === 0}>Simpan</button>
	{/snippet}
</Modal>

<Modal open={checkoutOpen} title="Catat tanggal keluar" width="sm" onclose={() => (checkoutOpen = false)}>
	<form id="co-form" onsubmit={submitCheckout} class="field">
		<label for="co-date">Tanggal keluar</label>
		<input id="co-date" type="date" class="input" bind:value={checkoutDate} required />
		<span class="field-hint">Setelah disimpan, status kamar otomatis kembali menjadi Tersedia.</span>
	</form>
	{#snippet footer()}
		<button type="button" class="btn btn-secondary" onclick={() => (checkoutOpen = false)}>Batal</button>
		<button type="submit" form="co-form" class="btn btn-primary" disabled={busy}>Simpan keluar</button>
	{/snippet}
</Modal>

<Modal open={accountOpen} title="Akun portal penyewa" width="sm" onclose={() => (accountOpen = false)}>
	<form id="acc-form" onsubmit={submitAccount} style="display:flex;flex-direction:column;gap:16px">
		<div class="field">
			<label for="ac-email">Email masuk</label>
			<input id="ac-email" type="email" class="input" bind:value={accForm.email} required />
		</div>
		<div class="field">
			<label for="ac-pw">Kata sandi baru</label>
			<input id="ac-pw" type="password" class="input" minlength="8" bind:value={accForm.password} placeholder="Minimal 8 karakter" required />
		</div>
	</form>
	{#snippet footer()}
		<button type="button" class="btn btn-secondary" onclick={() => (accountOpen = false)}>Batal</button>
		<button type="submit" form="acc-form" class="btn btn-primary" disabled={busy}>Simpan akun</button>
	{/snippet}
</Modal>

<ConfirmDialog
	open={archiveOpen}
	title="Arsipkan penyewa"
	message="Akun portal penyewa akan dinonaktifkan, tetapi riwayat tagihan dan pembayaran tetap tersimpan."
	confirmLabel="Arsipkan"
	danger
	{busy}
	onconfirm={doArchive}
	onclose={() => (archiveOpen = false)}
/>

<style>
	.back-link { display: inline-flex; align-items: center; gap: 6px; font-size: 13px; color: var(--text-secondary); margin-bottom: var(--s-2); }
	.kpi-row { display: grid; grid-template-columns: repeat(4, minmax(0, 1fr)); gap: var(--s-3); margin-bottom: var(--s-5); }
	.kpi { padding: var(--s-4); display: flex; flex-direction: column; gap: 4px; font-size: 13px; }
	.kpi strong { font-size: 20px; font-weight: 500; }
	.tone-ok { color: var(--paid); }
	.detail-grid { display: grid; grid-template-columns: 1fr 1.3fr; gap: var(--s-4); align-items: start; }
	.col { display: flex; flex-direction: column; gap: var(--s-4); }
	.sec-head { display: flex; align-items: center; justify-content: space-between; margin-bottom: var(--s-3); }
	.panel-head { padding: var(--s-4) var(--s-5); border-bottom: 1px solid var(--border); }
	.kv { display: grid; grid-template-columns: 120px 1fr; gap: 10px var(--s-3); font-size: 13px; margin: 0; }
	.kv dt { color: var(--text-muted); }
	.kv dd { margin: 0; color: var(--text); }
	.hist-list { display: flex; flex-direction: column; gap: var(--s-3); }
	.hist-row { display: flex; align-items: center; gap: var(--s-3); }
	.row-link { font-weight: 500; }
	.row-link:hover { color: var(--accent-ink); text-decoration: underline; }
	@media (max-width: 960px) {
		.detail-grid { grid-template-columns: 1fr; }
		.kpi-row { grid-template-columns: repeat(2, 1fr); }
	}
</style>
