# The fixture's scope

A scope names a trait for `Unit`, so every test there can call it.

```php
declare(strict_types=1);

trait Greets
{
    public function greet(): string
    {
        return 'hello';
    }
}

uses(Greets::class)->in('Unit');
```
