<script lang="ts">
	import { onMount } from 'svelte';
	import { api, qs, ApiError } from '$lib/api';
	import { auth } from '$lib/stores/auth.svelte';
	import { toast } from '$lib/stores/toast.svelte';
	import { rupiah, dateId, expenseCategoryLabel, todayIso } from '$lib/format';
	import Icon from '$lib/components/Icon.svelte';
	import Modal from '$lib/components/Modal.svelte';
	import ConfirmDialog from '$lib/components/ConfirmDialog.svelte';
	import Pagination from '$lib/components/Pagination.svelte';
	import EmptyState from '$lib/components/EmptyState.svelte';
	import Skeleton from '$lib/components/Skeleton.svelte';

	type Expense = {
		id: number;
		property_id: number | null;
		property_name: string | null;
		category: string;
		description: string;
		amount: number;
		spent_at: string;
		notes: string | null;
		recorded_by_name: string | null;
	};

	let items = $state<Expense[]>([]);
	let total = $state(0);
	let totalAmount = $state(0);
	let page = $state(1);
	let perPage = 15;
	let loading = $state(true);
	let properties = $state<{ id: number; name: string }[]>([]);

	let q = $state('');
	let category = $state('');
	let propertyId = $state('');
	let from = $state('');
	let to = $state('');

	let modalOpen = $state(false);
	let editing = $state<Expense | null>(null);
	let delTarget = $state<Expense | null>(null);
	let busy = $state(false);
	let form = $state({ property_id: '', category: 'maintenance', description: '', amount: 0, spent_at: todayIso(), notes: '' });

	async function load() {
		loading = true;
		try {
			const res = await api<{ items: Expense[]; total: number; total_amount: number }>(
				'/expenses' + qs({ q, category, property_id: propertyId, from, to, page, per_page: perPage })
			);
			items = res.items;
			total = res.total;
			totalAmount = res.total_amount;
		} catch (e: unknown) {
			toast.error(e instanceof Error ? e.message : 'Gagal memuat pengeluaran');
		} finally {
			loading = false;
		}
	}

	onMount(async () => {
		properties = await api('/properties');
		await load();
	});

	function openCreate() {
		editing = null;
		form = { property_id: '', category: 'maintenance', description: '', amount: 0, spent_at: todayIso(), notes: '' };
		modalOpen = true;
	}

	function openEdit(ex: Expense) {
		editing = ex;
		form = {
			property_id: ex.property_id ? String(ex.property_id) : '',
			category: ex.category,
			description: ex.description,
			amount: ex.amount,
			spent_at: ex.spent_at,
			notes: ex.notes ?? ''
		};
		modalOpen = true;
	}

	async function save(e: SubmitEvent) {
		e.preventDefault();
		busy = true;
		const body = {
			property_id: form.property_id ? Number(form.property_id) : null,
			category: form.category,
			description: form.description,
			amount: Number(form.amount),
			spent_at: form.spent_at,
			notes: form.notes
		};
		try {
			if (editing) {
				await api(`/expenses/${editing.id}`, { method: 'PUT', body });
				toast.ok('Pengeluaran diperbarui');
			} else {
				await api('/expenses', { method: 'POST', body });
				toast.ok('Pengeluaran dicatat');
			}
			modalOpen = false;
			await load();
		} catch (err) {
			toast.error(err instanceof ApiError ? err.message : 'Gagal menyimpan');
		} finally {
			busy = false;
		}
	}

	async function doDelete() {
		if (!delTarget) return;
		busy = true;
		try {
			await api(`/expenses/${delTarget.id}`, { method: 'DELETE' });
			toast.ok('Pengeluaran dihapus');
			delTarget = null;
			await load();
		} catch (err) {
			toast.error(err instanceof Error ? err.message : 'Gagal menghapus');
		} finally {
			busy = false;
		}
	}
</script>

<svelte:head>
	<title>Pengeluaran — Kosan</title>
</svelte:head>

<div class="enter">
	<div class="page-head">
		<div>
			<h1>Pengeluaran</h1>
			<p class="page-sub">Catat biaya perawatan, listrik area umum, internet, dan kebersihan properti</p>
		</div>
		<div class="page-actions">
			<button type="button" class="btn btn-primary" onclick={openCreate}>
				<Icon name="plus" size={16} />
				<span>Catat pengeluaran</span>
			</button>
		</div>
	</div>

	<div class="toolbar">
		<div class="toolbar-group">
			<div class="search-box">
				<span class="search-ico"><Icon name="search" size={16} /></span>
				<input class="input" placeholder="Cari keterangan" bind:value={q} oninput={() => { page = 1; load(); }} />
			</div>
			<select class="select" style="width:170px;height:36px" bind:value={category} onchange={() => { page = 1; load(); }}>
				<option value="">Semua kategori</option>
				<option value="maintenance">Perawatan</option>
				<option value="electricity">Listrik</option>
				<option value="water">Air</option>
				<option value="internet">Internet</option>
				<option value="cleaning">Kebersihan</option>
				<option value="tax">Pajak & retribusi</option>
				<option value="other">Lainnya</option>
			</select>
			<select class="select" style="width:190px;height:36px" bind:value={propertyId} onchange={() => { page = 1; load(); }}>
				<option value="">Semua properti</option>
				{#each properties as pr}
					<option value={String(pr.id)}>{pr.name}</option>
				{/each}
			</select>
			<input type="date" class="input" style="width:146px;height:36px" bind:value={from} onchange={() => { page = 1; load(); }} />
			<input type="date" class="input" style="width:146px;height:36px" bind:value={to} onchange={() => { page = 1; load(); }} />
		</div>
		<div class="total-chip">
			<span class="muted">Total:</span>
			<strong class="mono">{rupiah(totalAmount)}</strong>
		</div>
	</div>

	<div class="card-flush">
		{#if loading}
			<div style="padding: var(--s-5)"><Skeleton height="220px" /></div>
		{:else if items.length === 0}
			<EmptyState icon="wallet" title="Belum ada pengeluaran tercatat" />
		{:else}
			<div class="table-wrap desktop-table">
				<table class="data">
					<thead>
						<tr>
							<th>Tanggal</th>
							<th>Keterangan</th>
							<th>Kategori</th>
							<th>Properti</th>
							<th class="text-right">Nominal</th>
							<th class="text-right">Aksi</th>
						</tr>
					</thead>
					<tbody>
						{#each items as ex}
							<tr>
								<td class="secondary">{dateId(ex.spent_at)}</td>
								<td>
									<div style="font-weight:500">{ex.description}</div>
									{#if ex.notes}<div class="muted" style="font-size:12px">{ex.notes}</div>{/if}
								</td>
								<td><span class="cat-tag">{expenseCategoryLabel(ex.category)}</span></td>
								<td class="secondary">{ex.property_name ?? 'Umum'}</td>
								<td class="text-right mono" style="font-weight:500">{rupiah(ex.amount)}</td>
								<td class="text-right">
									<button type="button" class="btn btn-ghost btn-sm" onclick={() => openEdit(ex)}>Ubah</button>
									{#if auth.isOwner}
										<button type="button" class="btn btn-ghost btn-sm" style="color:var(--overdue)" onclick={() => (delTarget = ex)}>Hapus</button>
									{/if}
								</td>
							</tr>
						{/each}
					</tbody>
				</table>
			</div>
			<div class="mobile-list">
				{#each items as ex}
					<div class="mobile-row-card">
						<div class="mobile-row-top">
							<span style="font-weight:500">{ex.description}</span>
							<span class="mono" style="font-weight:500">{rupiah(ex.amount)}</span>
						</div>
						<div class="mobile-row-meta">
							<span>{expenseCategoryLabel(ex.category)} · {dateId(ex.spent_at)}</span>
							<button type="button" class="btn btn-ghost btn-sm" onclick={() => openEdit(ex)}>Ubah</button>
						</div>
					</div>
				{/each}
			</div>
			<Pagination {page} {perPage} {total} onpage={(p) => { page = p; load(); }} />
		{/if}
	</div>
</div>

<Modal open={modalOpen} title={editing ? 'Ubah pengeluaran' : 'Catat pengeluaran'} onclose={() => (modalOpen = false)}>
	<form id="exp-form" onsubmit={save} class="form-grid">
		<div class="field form-span-2">
			<label for="ex-desc">Keterangan</label>
			<input id="ex-desc" class="input" bind:value={form.description} placeholder="Misal: Perbaikan AC kamar B4" required />
		</div>
		<div class="field">
			<label for="ex-cat">Kategori</label>
			<select id="ex-cat" class="select" bind:value={form.category}>
				<option value="maintenance">Perawatan</option>
				<option value="electricity">Listrik</option>
				<option value="water">Air</option>
				<option value="internet">Internet</option>
				<option value="cleaning">Kebersihan</option>
				<option value="tax">Pajak & retribusi</option>
				<option value="other">Lainnya</option>
			</select>
		</div>
		<div class="field">
			<label for="ex-prop">Properti (opsional)</label>
			<select id="ex-prop" class="select" bind:value={form.property_id}>
				<option value="">Umum / semua properti</option>
				{#each properties as pr}
					<option value={String(pr.id)}>{pr.name}</option>
				{/each}
			</select>
		</div>
		<div class="field">
			<label for="ex-amt">Nominal (Rp)</label>
			<input id="ex-amt" type="number" min="1" class="input mono" bind:value={form.amount} required />
		</div>
		<div class="field">
			<label for="ex-date">Tanggal</label>
			<input id="ex-date" type="date" class="input" bind:value={form.spent_at} required />
		</div>
		<div class="field form-span-2">
			<label for="ex-note">Catatan (opsional)</label>
			<textarea id="ex-note" class="textarea" rows="2" bind:value={form.notes}></textarea>
		</div>
	</form>
	{#snippet footer()}
		<button type="button" class="btn btn-secondary" onclick={() => (modalOpen = false)}>Batal</button>
		<button type="submit" form="exp-form" class="btn btn-primary" disabled={busy}>Simpan</button>
	{/snippet}
</Modal>

<ConfirmDialog
	open={!!delTarget}
	title="Hapus pengeluaran"
	message={delTarget ? `Hapus catatan "${delTarget.description}" sebesar ${rupiah(delTarget.amount)}?` : ''}
	confirmLabel="Hapus"
	danger
	{busy}
	onconfirm={doDelete}
	onclose={() => (delTarget = null)}
/>

<style>
	.total-chip { font-size: 13px; display: inline-flex; align-items: center; gap: 6px; padding: 6px 12px; background: var(--surface-raised); border: 1px solid var(--border); border-radius: var(--r-md); }
	.cat-tag { display: inline-flex; padding: 3px 8px; border-radius: 6px; font-size: 12px; background: var(--bg-subtle); color: var(--text-secondary); }
</style>
