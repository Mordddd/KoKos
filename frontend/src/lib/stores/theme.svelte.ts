class ThemeStore {
	mode = $state<'light' | 'dark'>('light');

	init() {
		if (typeof window === 'undefined') return;
		const saved = localStorage.getItem('kosan-theme');
		this.mode = saved === 'dark' ? 'dark' : 'light';
		this.apply();
	}

	toggle() {
		this.mode = this.mode === 'light' ? 'dark' : 'light';
		if (typeof window !== 'undefined') {
			localStorage.setItem('kosan-theme', this.mode);
		}
		this.apply();
	}

	set(mode: 'light' | 'dark') {
		this.mode = mode;
		if (typeof window !== 'undefined') {
			localStorage.setItem('kosan-theme', mode);
		}
		this.apply();
	}

	private apply() {
		if (typeof document === 'undefined') return;
		if (this.mode === 'dark') {
			document.documentElement.dataset.theme = 'dark';
		} else {
			delete document.documentElement.dataset.theme;
		}
	}
}

export const theme = new ThemeStore();
