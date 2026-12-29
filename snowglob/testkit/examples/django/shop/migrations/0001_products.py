from django.db import migrations, models


class Migration(migrations.Migration):
    initial = True
    operations = [migrations.CreateModel("Product", [
        ("id", models.BigAutoField(primary_key=True)), ("name", models.TextField()), ("stock", models.PositiveIntegerField())])]
