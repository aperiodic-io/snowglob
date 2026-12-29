from django.db import migrations


def add(apps, _):
    Product = apps.get_model("shop", "Product")
    Product.objects.bulk_create(Product(name=f"product {i}", stock=i) for i in range(1, 1001))


class Migration(migrations.Migration):
    dependencies = [("shop", "0001_products")]
    operations = [migrations.RunPython(add, migrations.RunPython.noop)]
