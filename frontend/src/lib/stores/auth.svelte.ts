import { api } from '$lib/api';

export type User = {
	id: number;
	name: string;
	email: string;
	role: 'owner' | 'staff' | 'tenant';
	tenant_id: number | null;
	organization_id: number;
	organization_name: string;
};

class AuthStore {
	user = $state<User | null>(null);
	loaded = $state(false);
	loading = $state(false);

	get isStaff() {
		return this.user?.role === 'owner' || this.user?.role === 'staff';
	}
	get isOwner() {
		return this.user?.role === 'owner';
	}
	get isTenant() {
		return this.user?.role === 'tenant';
	}

	async load(force = false): Promise<User | null> {
		if (this.loaded && !force) return this.user;
		this.loading = true;
		try {
			const res = await api<{ user: User }>('/auth/me', { redirectOn401: false });
			this.user = res.user;
		} catch {
			this.user = null;
		} finally {
			this.loaded = true;
			this.loading = false;
		}
		return this.user;
	}

	async login(email: string, password: string): Promise<User> {
		const res = await api<{ user: User }>('/auth/login', {
			method: 'POST',
			body: { email, password },
			redirectOn401: false
		});
		this.user = res.user;
		this.loaded = true;
		return res.user;
	}

	async logout(): Promise<void> {
		try {
			await api('/auth/logout', { method: 'POST', redirectOn401: false });
		} finally {
			this.user = null;
			this.loaded = true;
		}
	}
}

export const auth = new AuthStore();
