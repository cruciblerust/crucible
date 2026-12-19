# Mixed

A PHP test run beside the Vue component tests in one Crucible run.

```php
require_once __DIR__ . '/../src/Calculator.php';

it('meets the php side', function (): void {
    expect(calculator_add(1, 1))->toBe(2);
});
```
